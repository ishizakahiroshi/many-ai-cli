//! Bounded Hub input state and wrapper processed watermark, from input_gate.go.
//! These state components live inside the single session owner; they are not a
//! second session manager. Sending/settling is the owner's asynchronous lane.
use crate::proto::core::{
    AckDisposition, INITIAL_PROMPT_GATE_TIMEOUT, INPUT_QUEUE_LIMIT, InputFrame,
    InputHighWatermarks, InputSeq, ProcessedInput, WrapperConnectionId,
};
use crate::proto::time::Timestamp;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Mutex,
};

/// Which check a queued or inflight frame must pass again before it is resent.
/// The mark follows the bytes through every queue (audit C21): a frame that lost
/// it would go out as plain `Internal` input after a reconnect, and the first
/// instruction's Enter could answer a folder-trust or tool prompt (K14).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InputGuard {
    #[default]
    Plain,
    /// Written as `GuardedInternal` (relay and orchestration text).
    Guarded,
    /// Written as `InitialPrompt` (the first instruction).
    InitialPrompt,
}
impl InputGuard {
    fn from_guarded(guarded: bool) -> Self {
        if guarded { Self::Guarded } else { Self::Plain }
    }
}
#[derive(Clone, Debug)]
struct Inflight {
    connection: WrapperConnectionId,
    bytes: Vec<u8>,
    /// Its resend after a reconnect has to pass the same approval check again
    /// (audit N03, C21), never go out as plain input.
    guard: InputGuard,
}
#[derive(Default)]
pub struct InputState {
    sequence: i64,
    pending: VecDeque<(Vec<u8>, InputGuard)>,
    inflight: BTreeMap<InputSeq, Inflight>,
    resend: Vec<InputFrame>,
    /// The frames in `resend` that came from marked inflight entries.
    resend_guard: BTreeMap<InputSeq, InputGuard>,
    ack_capable: bool,
    initial_gate: Option<Timestamp>,
    /// Told when a first instruction kept for the reconnect is dropped there.
    initial_drop_notice: Option<InitialDropNotice>,
}
/// Called with why a kept first instruction was dropped (audit C21).
pub type InitialDropNotice = std::sync::Arc<dyn Fn(String) + Send + Sync>;
impl InputState {
    /// Cold reattach must start above the wrapper's processed/received range;
    /// warm reattach keeps any higher locally allocated sequence.
    pub fn observe_high_watermark(&mut self, sequence: InputSeq) {
        self.sequence = self.sequence.max(sequence.0);
    }
    pub fn set_initial_gate(&mut self, now: Timestamp) {
        self.initial_gate = Some(now);
    }
    pub fn clear_initial_gate(&mut self) {
        self.initial_gate = None;
    }
    pub fn initial_prompt_phase(&self) -> bool {
        self.initial_gate.is_some()
    }
    pub fn gated(&self, now: Timestamp) -> bool {
        self.initial_gate.is_some_and(|at| {
            now.duration_since(at).unwrap_or_default() < INITIAL_PROMPT_GATE_TIMEOUT
        })
    }
    pub fn set_initial_drop_notice(&mut self, notice: InitialDropNotice) {
        self.initial_drop_notice = Some(notice);
    }
    /// Takes the notice, so it is told at most once.
    pub fn take_initial_drop_notice(&mut self) -> Option<InitialDropNotice> {
        self.initial_drop_notice.take()
    }
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }
    pub fn inflight_len(&self) -> usize {
        self.inflight.len()
    }
    pub fn resend_len(&self) -> usize {
        self.resend.len()
    }
    pub fn ack_capable(&self) -> bool {
        self.ack_capable
    }
    pub fn enqueue(&mut self, bytes: Vec<u8>) -> bool {
        self.enqueue_with(bytes, InputGuard::Plain)
    }
    /// `enqueue` keeping the mark the bytes were written with.
    pub fn enqueue_with(&mut self, bytes: Vec<u8>, guard: InputGuard) -> bool {
        self.pending.push_back((bytes, guard));
        let dropped = self.pending.len() > INPUT_QUEUE_LIMIT;
        if dropped {
            self.pending.pop_front();
        }
        dropped
    }
    pub fn requeue_front(&mut self, frames: impl IntoIterator<Item = Vec<u8>>) {
        self.requeue_front_marked(frames.into_iter().map(|bytes| (bytes, InputGuard::Plain)));
    }
    pub fn requeue_front_marked(
        &mut self,
        frames: impl IntoIterator<Item = (Vec<u8>, InputGuard)>,
    ) {
        let mut all: VecDeque<_> = frames.into_iter().collect();
        all.append(&mut self.pending);
        while all.len() > INPUT_QUEUE_LIMIT {
            all.pop_front();
        }
        self.pending = all;
    }
    pub fn take_pending(&mut self) -> Vec<Vec<u8>> {
        self.pending.drain(..).map(|(bytes, _)| bytes).collect()
    }
    /// Takes the queue with the mark of each entry.
    pub fn take_pending_marked(&mut self) -> Vec<(Vec<u8>, InputGuard)> {
        self.pending.drain(..).collect()
    }
    pub fn reserve(&mut self, connection: WrapperConnectionId, bytes: Vec<u8>) -> InputFrame {
        self.reserve_with(connection, bytes, InputGuard::Plain)
    }
    /// `reserve` for a frame that must pass `guard`'s check again when resent.
    pub fn reserve_with(
        &mut self,
        connection: WrapperConnectionId,
        bytes: Vec<u8>,
        guard: InputGuard,
    ) -> InputFrame {
        if bytes.is_empty() {
            return InputFrame {
                seq: InputSeq(0),
                bytes,
            };
        }
        loop {
            self.sequence = self.sequence.checked_add(1).filter(|n| *n > 0).unwrap_or(1);
            if !self.inflight.contains_key(&InputSeq(self.sequence)) {
                break;
            }
        }
        let frame = InputFrame {
            seq: InputSeq(self.sequence),
            bytes,
        };
        self.admit(connection, &frame, guard);
        frame
    }
    /// `reserve` for a `GuardedInternal` frame. Should the wrapper drop before
    /// it ACKs, the frame is resent only through the guarded check.
    pub fn reserve_guarded(
        &mut self,
        connection: WrapperConnectionId,
        bytes: Vec<u8>,
    ) -> InputFrame {
        self.reserve_with(connection, bytes, InputGuard::Guarded)
    }
    pub fn readmit(&mut self, connection: WrapperConnectionId, frame: &InputFrame) -> bool {
        self.admit(connection, frame, InputGuard::Plain)
    }
    /// `readmit` for a guarded frame being resent.
    pub fn readmit_guarded(&mut self, connection: WrapperConnectionId, frame: &InputFrame) -> bool {
        self.admit(connection, frame, InputGuard::Guarded)
    }
    /// `readmit` for a frame being resent with the mark it was written with.
    pub fn readmit_with(
        &mut self,
        connection: WrapperConnectionId,
        frame: &InputFrame,
        guard: InputGuard,
    ) -> bool {
        self.admit(connection, frame, guard)
    }
    fn admit(
        &mut self,
        connection: WrapperConnectionId,
        frame: &InputFrame,
        guard: InputGuard,
    ) -> bool {
        if frame.seq.0 <= 0 {
            return false;
        }
        self.inflight.insert(
            frame.seq,
            Inflight {
                connection,
                bytes: frame.bytes.clone(),
                guard,
            },
        );
        while self.inflight.len() > INPUT_QUEUE_LIMIT {
            self.inflight.pop_first();
        }
        true
    }
    pub fn release(&mut self, connection: WrapperConnectionId, seq: InputSeq) -> bool {
        if self
            .inflight
            .get(&seq)
            .is_some_and(|f| f.connection == connection)
        {
            self.inflight.remove(&seq);
            true
        } else {
            false
        }
    }
    pub fn acknowledge(
        &mut self,
        connection: WrapperConnectionId,
        seq: InputSeq,
    ) -> AckDisposition {
        self.ack_capable = true;
        if self
            .inflight
            .get(&seq)
            .is_some_and(|f| f.connection != connection)
        {
            return AckDisposition::WrongConnection;
        }
        if self.release(connection, seq) {
            AckDisposition::Removed
        } else {
            AckDisposition::CapabilityObserved
        }
    }
    pub fn disconnected(
        &mut self,
        connection: WrapperConnectionId,
        connection_ack_seen: bool,
    ) -> usize {
        let ids: Vec<_> = self
            .inflight
            .iter()
            .filter(|(_, f)| f.connection == connection)
            .map(|(seq, _)| *seq)
            .collect();
        let mut frames = Vec::new();
        for seq in ids {
            let data = self.inflight.remove(&seq).unwrap();
            if self.ack_capable || connection_ack_seen {
                frames.push((
                    InputFrame {
                        seq,
                        bytes: data.bytes,
                    },
                    data.guard,
                ));
            }
        }
        let n = frames.len();
        self.requeue_resend_with(frames);
        n
    }
    pub fn requeue_resend(&mut self, frames: impl IntoIterator<Item = InputFrame>) {
        self.requeue_resend_with(frames.into_iter().map(|frame| (frame, InputGuard::Plain)));
    }
    /// Requeues frames for resend with whether each was written guarded.
    pub fn requeue_resend_marked(&mut self, frames: impl IntoIterator<Item = (InputFrame, bool)>) {
        self.requeue_resend_with(
            frames
                .into_iter()
                .map(|(frame, guarded)| (frame, InputGuard::from_guarded(guarded))),
        );
    }
    /// Requeues frames for resend with the mark each was written with.
    pub fn requeue_resend_with(
        &mut self,
        frames: impl IntoIterator<Item = (InputFrame, InputGuard)>,
    ) {
        for (frame, guard) in frames {
            if guard == InputGuard::Plain {
                self.resend_guard.remove(&frame.seq);
            } else {
                self.resend_guard.insert(frame.seq, guard);
            }
            self.resend.push(frame);
        }
        self.resend.sort_by_key(|f| f.seq);
        if self.resend.len() > INPUT_QUEUE_LIMIT {
            for dropped in self.resend.drain(..self.resend.len() - INPUT_QUEUE_LIMIT) {
                self.resend_guard.remove(&dropped.seq);
            }
        }
    }
    pub fn take_resend(&mut self) -> Vec<InputFrame> {
        self.take_resend_with()
            .into_iter()
            .map(|(frame, _)| frame)
            .collect()
    }
    /// Takes the resend queue with whether each frame was written guarded.
    pub fn take_resend_marked(&mut self) -> Vec<(InputFrame, bool)> {
        self.take_resend_with()
            .into_iter()
            .map(|(frame, guard)| (frame, guard == InputGuard::Guarded))
            .collect()
    }
    /// Takes the resend queue with the mark each frame was written with.
    pub fn take_resend_with(&mut self) -> Vec<(InputFrame, InputGuard)> {
        let marks = std::mem::take(&mut self.resend_guard);
        std::mem::take(&mut self.resend)
            .into_iter()
            .map(|frame| {
                let guard = marks.get(&frame.seq).copied().unwrap_or_default();
                (frame, guard)
            })
            .collect()
    }
    pub fn clear(&mut self) {
        self.pending.clear();
        self.inflight.clear();
        self.resend.clear();
        self.resend_guard.clear();
        self.initial_gate = None;
        self.initial_drop_notice = None;
    }
}
#[derive(Default)]
pub struct ProcessedInputState(Mutex<(i64, i64)>);
impl ProcessedInput for ProcessedInputState {
    fn watermarks(&self) -> InputHighWatermarks {
        let state = self.0.lock().unwrap_or_else(|p| p.into_inner());
        InputHighWatermarks {
            processed: InputSeq(state.0),
            received: InputSeq(state.1),
        }
    }
    fn received(&self, sequence: InputSeq) {
        let mut state = self.0.lock().unwrap_or_else(|p| p.into_inner());
        state.1 = state.1.max(sequence.0);
    }
    fn mark_processed(&self, sequence: InputSeq) {
        let mut state = self.0.lock().unwrap_or_else(|p| p.into_inner());
        state.0 = state.0.max(sequence.0);
    }
    fn already_processed(&self, sequence: InputSeq) -> bool {
        sequence.0 > 0 && sequence.0 <= self.0.lock().unwrap_or_else(|p| p.into_inner()).0
    }
}
pub fn split_bracketed_paste_submit(bytes: &[u8]) -> (&[u8], &[u8]) {
    if bytes.ends_with(b"\x1b[201~\r") {
        bytes.split_at(bytes.len() - 1)
    } else {
        (bytes, &[])
    }
}
