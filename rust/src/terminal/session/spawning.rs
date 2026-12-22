use super::*;
impl SpawnAdmission for SessionEngine {
    fn reserve_children(
        &self,
        request: AdmissionRequest,
        limits: AdmissionLimits,
    ) -> Result<AdmissionReservation, AdmissionError> {
        let mut state = lock(&self.state);
        // HTTP proofs retain auth-revocation epochs, but are not WebSocket
        // memberships. Go permits these requests without an open browser socket.
        if request
            .origin
            .auth_epoch()
            .is_some_and(|epoch| epoch != state.auth_epoch)
        {
            return Err(AdmissionError::ParentNotFound);
        }
        state.admission.reserve_children(request, limits)
    }
    fn release_children(&self, admission: &AdmissionId) -> bool {
        lock(&self.state).admission.release_children(admission)
    }
    fn consume_children(&self, admission: &AdmissionId, slots: i64) -> bool {
        lock(&self.state)
            .admission
            .consume_children(admission, slots)
    }
    fn admission_matches(
        &self,
        admission: &AdmissionId,
        parent: LiveSessionId,
        slots: i64,
    ) -> bool {
        lock(&self.state)
            .admission
            .admission_matches(admission, parent, slots)
    }
}
impl SessionEngine {
    /// Create a cancellation effect only for the exact wrapper binding that was
    /// checked by the caller. A replacement wrapper must not inherit a stale
    /// registration rollback.
    pub(crate) fn stop_bound(
        &self,
        binding: SessionBinding,
        reason: StopReason,
        _now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        let state = lock(&self.state);
        let session = state
            .sessions
            .get(&binding.session)
            .ok_or(SessionError::NotFound(binding.session))?;
        if session.binding != binding {
            return Err(SessionError::StaleBinding);
        }
        Ok(CoreEffects(vec![CoreEffect::CancelSession {
            binding,
            reason,
        }]))
    }
    /// A start that continues stopped row `from` was launched and has not
    /// registered or failed yet (its wrapper is still starting).
    pub fn resume_pending(&self, from: DbSessionId) -> bool {
        lock(&self.state)
            .spawn_proofs
            .values()
            .any(|pending| pending.metadata.resumed_from == Some(from))
    }
}
impl ProviderUpdateAdmission for SessionEngine {
    fn begin_provider_spawn(
        &self,
        provider: &str,
    ) -> Result<ProviderSpawnLease, ProviderAdmissionError> {
        lock(&self.state).admission.begin_provider_spawn(provider)
    }
    fn end_provider_spawn(&self, lease: ProviderSpawnLease) {
        let mut state = lock(&self.state);
        state.spawn_proofs.retain(|_, pending| {
            pending.lease.id != lease.id || pending.lease.provider != lease.provider
        });
        state.admission.end_provider_spawn(&lease);
    }
    fn begin_provider_update(
        &self,
        provider: &str,
    ) -> Result<ProviderUpdateLease, ProviderAdmissionError> {
        lock(&self.state).admission.begin_provider_update(provider)
    }
    fn end_provider_update(&self, lease: ProviderUpdateLease) {
        lock(&self.state).admission.end_provider_update(&lease);
    }
    fn provider_session_count(&self, provider: &str) -> usize {
        lock(&self.state).admission.provider_session_count(provider)
    }
}
impl WrappedSessionSpawner for SessionEngine {
    fn start_wrapped<'a>(
        &'a self,
        mut request: WrappedStartRequest,
        waiter: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnStartOutcome> {
        Box::pin(async move {
            let spec = &mut request.spec;
            // A provider reached over ACP is never started as a terminal session.
            // (A `human_only` terminal provider is: the ordinary and grid starts
            // that call this accept it only with the dashboard's proof.)
            if let Some(reason) = crate::profile::declared::acp_refusal(&spec.provider) {
                return SpawnStartOutcome::Failed(reason.into());
            }
            let lease = if let Some(id) = spec.spawn_attempt {
                ProviderSpawnLease {
                    id,
                    provider: spec.provider.clone(),
                }
            } else {
                match self.begin_provider_spawn(&spec.provider) {
                    Ok(lease) => lease,
                    Err(error) => {
                        return SpawnStartOutcome::Failed(format!(
                            "provider admission failed: {error:?}"
                        ));
                    }
                }
            };
            let proof = match SpawnRegistrationProof::issue() {
                Ok(proof) => proof,
                Err(_) => {
                    self.end_provider_spawn(lease);
                    return SpawnStartOutcome::Failed(
                        "registration proof generation failed".into(),
                    );
                }
            };
            {
                let mut state = lock(&self.state);
                if state
                    .spawn_proofs
                    .values()
                    .any(|pending| pending.lease.id == lease.id)
                {
                    return SpawnStartOutcome::Failed("start attempt is already launched".into());
                }
                state.spawn_proofs.insert(
                    crate::approval::identity::digest(proof.as_header_value()),
                    PendingSpawn {
                        lease: lease.clone(),
                        metadata: spec.registration_metadata.clone(),
                    },
                );
            }
            spec.registration_proof = Some(proof);
            spec.spawn_attempt = Some(lease.id);
            let outcome = match self.spawner.start_wrapped(request, waiter).await {
                SpawnStartOutcome::Started { pid: 0 } => {
                    SpawnStartOutcome::Failed("launcher reported an invalid native PID".into())
                }
                other => other,
            };
            // Native Start is not registration. Keep admission/proof while the
            // accepted process runs, even if its HTTP observer disconnects.
            // Registration or the exact process-owner failure releases it.
            if matches!(
                outcome,
                SpawnStartOutcome::Failed(_) | SpawnStartOutcome::HubStopped
            ) {
                self.end_provider_spawn(lease);
            }
            outcome
        })
    }
    fn spawn_and_wait<'a>(
        &'a self,
        mut spec: WrappedSpawnSpec,
        wait: Duration,
        waiter: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnWaitOutcome> {
        Box::pin(async move {
            // Every caller of this start is a Hub path that no person typed
            // (child, relay, routine, board run, sign-in or usage probe of a
            // subscription), so a provider that only a person drives is refused.
            if let Some(reason) = crate::profile::declared::automation_refusal(&spec.provider) {
                return SpawnWaitOutcome::Failed(reason.into());
            }
            let lease = if let Some(id) = spec.spawn_attempt {
                ProviderSpawnLease {
                    id,
                    provider: spec.provider.clone(),
                }
            } else {
                match self.begin_provider_spawn(&spec.provider) {
                    Ok(lease) => lease,
                    Err(error) => {
                        return SpawnWaitOutcome::Failed(format!(
                            "provider admission failed: {error:?}"
                        ));
                    }
                }
            };
            let proof = match SpawnRegistrationProof::issue() {
                Ok(proof) => proof,
                Err(_) => {
                    self.end_provider_spawn(lease);
                    return SpawnWaitOutcome::Failed("registration proof generation failed".into());
                }
            };
            {
                let mut state = lock(&self.state);
                if state
                    .spawn_proofs
                    .values()
                    .any(|pending| pending.lease.id == lease.id)
                {
                    return SpawnWaitOutcome::Failed("start attempt is already launched".into());
                }
                state.spawn_proofs.insert(
                    crate::approval::identity::digest(proof.as_header_value()),
                    PendingSpawn {
                        lease: lease.clone(),
                        metadata: spec.registration_metadata.clone(),
                    },
                );
            }
            spec.registration_proof = Some(proof);
            spec.spawn_attempt = Some(lease.id);
            let outcome = self.spawner.spawn_and_wait(spec, wait, waiter).await;
            // An expired/disconnected HTTP waiter says nothing about an accepted
            // wrapper's lifetime. Its lease is consumed only by registration or by
            // the process owner's explicit terminal startup-failure callback.
            match &outcome {
                SpawnWaitOutcome::Registered(binding) => {
                    if self
                        .details(binding.session)
                        .is_none_or(|s| s.binding != *binding)
                    {
                        return SpawnWaitOutcome::Failed(
                            "launcher reported an unregistered binding".into(),
                        );
                    }
                }
                SpawnWaitOutcome::Failed(_) | SpawnWaitOutcome::HubStopped => {
                    // A real process owner releases on terminal failure even if
                    // the HTTP waiter is gone. This observer cleanup is exact
                    // and idempotent; it cannot remove a registered session or
                    // a different provider's lease after the owner won first.
                    self.end_provider_spawn(lease);
                }
                _ => {}
            }
            outcome
        })
    }
}
impl SessionEngine {
    /// Read the canonical proof-bound startup metadata before an exact owner
    /// failure removes it. Callers use this for rollback, never label lookup.
    pub fn peek_spawn_metadata(
        &self,
        attempt: SpawnAttemptId,
        provider: &str,
    ) -> Option<SpawnRegistrationMetadata> {
        lock(&self.state)
            .spawn_proofs
            .values()
            .find(|pending| pending.lease.id == attempt && pending.lease.provider == provider)
            .map(|pending| pending.metadata.clone())
    }
    pub fn spawn_failed(
        &self,
        attempt: SpawnAttemptId,
        provider: &str,
    ) -> Result<CoreEffects, SessionError> {
        let mut state = lock(&self.state);
        state
            .spawn_proofs
            .retain(|_, pending| pending.lease.id != attempt || pending.lease.provider != provider);
        // A terminal owner may race registration consuming this exact lease.
        // Cleanup is idempotent and never removes a registered session or any
        // differently identified/provider-bound pending launch.
        state.admission.end_provider_spawn(&ProviderSpawnLease {
            id: attempt,
            provider: provider.into(),
        });
        Ok(CoreEffects::default())
    }
}

impl SessionEngine {
    pub fn provider_updating(&self, provider: &str) -> bool {
        lock(&self.state).admission.provider_updating(provider)
    }
}
