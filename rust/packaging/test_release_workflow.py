"""Offline release caller/handoff tests; no builds, credentials or network."""
import base64
import hashlib
import importlib.util
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "rust-release-workflow.py"
SPEC = importlib.util.spec_from_file_location("release_workflow", SCRIPT)
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)
SOURCE = "a" * 40
OTHER = "b" * 40
REPO = "owner/repo"
TAG = "v1.0.0"
# A push run of this repository's main branch: the runs the source CI gate judges.
TRUSTED = dict(head_repository={"full_name": REPO}, head_branch="main")


class ReleaseWorkflowTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="release-fixture-")
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name).resolve()

    def plan(self, **changes):
        args = dict(event="push", ref="refs/tags/v1.0.0", event_sha=SOURCE,
                    tag="v1.0.0", npm_only="false", channel="legacy", head=SOURCE, tag_commit=SOURCE)
        args.update(changes)
        return MODULE.release_plan(**args)

    def archives(self, directory=None, tag="v1.0.0"):
        directory = directory or self.root / "archives"
        directory.mkdir()
        for suffix in MODULE.SUFFIXES:
            path = directory / f"many-ai-cli-{tag[1:]}-{suffix}.zip"
            path.write_bytes((suffix + tag).encode())
        self.sums(directory)
        return directory

    def sums(self, directory):
        paths = sorted(p for p in directory.iterdir() if p.name != "SHA256SUMS.txt")
        (directory / "SHA256SUMS.txt").write_text("".join(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}\n" for p in paths), encoding="utf-8")

    def cli(self, *arguments, ok=True):
        result = subprocess.run([sys.executable, str(SCRIPT), *map(str, arguments)], capture_output=True, text=True, timeout=30)
        self.assertEqual(result.returncode == 0, ok, result.stdout + result.stderr)
        return result

    def test_full_push_and_tag_dispatch_match(self):
        self.assertEqual(self.plan()["mode"], "full")
        self.assertEqual(self.plan(event="workflow_dispatch", channel="full")["source_sha"], SOURCE)

    def test_legacy_dispatch_retains_boolean_contract(self):
        self.assertEqual(self.plan(event="workflow_dispatch", npm_only="true")["mode"], "npm")
        self.assertEqual(self.plan(event="workflow_dispatch", npm_only="false")["mode"], "full")

    def test_explicit_channel_does_not_build(self):
        for channel in ("npm", "homebrew", "winget"):
            with self.subTest(channel=channel):
                self.assertEqual(self.plan(event="workflow_dispatch", channel=channel)["mode"], channel)

    def test_audit_n39_a_channel_rerun_must_start_at_the_tag_like_a_full_release(self):
        # The scripts of the ref a run starts at receive the publishing
        # credential and npm's OIDC identity, so a rerun from a branch, or from
        # a commit other than the tag's, is refused whatever the channel.
        reruns = [dict(channel=channel) for channel in ("npm", "homebrew", "winget")]
        reruns.append(dict(channel="legacy", npm_only="true"))
        for rerun in reruns:
            for changes in ({"ref": "refs/heads/develop", "head": OTHER, "event_sha": OTHER},
                            {"ref": "refs/heads/main"}, {"event_sha": OTHER}, {"head": OTHER}, {"tag_commit": OTHER}):
                with self.subTest(rerun=rerun, changes=changes), self.assertRaisesRegex(ValueError, "at the requested tag"):
                    self.plan(event="workflow_dispatch", **rerun, **changes)

    def test_unrelated_branch_cannot_full_release_even_after_tag_checkout(self):
        for changes in ({"ref": "refs/heads/main"}, {"event_sha": OTHER}, {"head": OTHER}, {"tag_commit": OTHER}):
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                self.plan(event="workflow_dispatch", channel="full", **changes)

    def test_canonical_tags_only(self):
        for tag in ("v01.0.0", "1.0.0", "v1.0.0+build", "v1.0.0-01", "v1.0.0-rc..1", "v1.0.0\n", "--help", "v1.0.0/../../x"):
            with self.subTest(tag=tag), self.assertRaises(ValueError):
                MODULE.checked_tag(tag)
        self.assertEqual(MODULE.checked_tag("v1.0.0-rc.1"), "v1.0.0-rc.1")

    def test_notes_extracts_exact_section_and_rejects_empty_duplicate(self):
        text = "## [Unreleased]\nnext\n## [1.0.0] - date\n### Fixed\n- Useful fix\n## [0.9.0]\nold\n"
        self.assertEqual(MODULE.extract_notes(text, "v1.0.0"), "### Fixed\n- Useful fix\n")
        for bad in ("## [1.0.0]\n### Fixed\n<!-- placeholder -->", "## [1.0.0]\nx\n## [1.0.0]\ny", "## [1.0.01]\nx"):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                MODULE.extract_notes(bad, "v1.0.0")

    def test_release_date_is_the_tag_changelog_heading_date(self):
        text = "## [Unreleased]\n## [1.0.0] - 2026-11-16\n### Fixed\n- x\n## [0.9.0] - 2026-09-27\nold\n"
        self.assertEqual(MODULE.extract_release_date(text, "v1.0.0"), "2026-11-16")
        self.assertEqual(MODULE.extract_release_date(text, "v0.9.0"), "2026-09-27")
        for bad in ("## [1.0.0]\nx\n", "## [1.0.0] - TBD\nx\n", "## [1.0.0] - 2026-02-30\nx\n",
                    "## [1.0.0] - 2026-11-16 extra\nx\n", "## [1.0.0] - 2026-1-6\nx\n",
                    "## [1.0.0] - 2026-11-16\nx\n## [1.0.0] - 2026-11-17\ny\n", "## [1.0.01] - 2026-11-16\nx\n"):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                MODULE.extract_release_date(bad, "v1.0.0")

    def test_release_date_cli_reads_the_checkout_changelog(self):
        (self.root / "CHANGELOG.md").write_text("## [1.0.0] - 2026-11-16\n- x\n", encoding="utf-8")
        result = subprocess.run([sys.executable, str(SCRIPT), "release-date", "--tag", "v1.0.0"],
                                cwd=self.root, capture_output=True, text=True, timeout=30)
        self.assertEqual((result.returncode, result.stdout), (0, "2026-11-16\n"), result.stderr)
        result = subprocess.run([sys.executable, str(SCRIPT), "release-date", "--tag", "v2.0.0"],
                                cwd=self.root, capture_output=True, text=True, timeout=30)
        self.assertEqual(result.returncode, 1)
        self.assertEqual(result.stdout, "")

    def test_every_channel_preparation_passes_the_changelog_release_date(self):
        # winget-pkgs PR #481014: ReleaseDate (one of eight dropped fields) must
        # reach the helper from both callers, and a missing date stops the step.
        text = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        jobs = dict(re.findall(r"^  ([a-z]+):\n(.*?)(?=^  [a-z]+:|\Z)", text.split("jobs:\n", 1)[1], re.M | re.S))
        steps = [(name, step) for name, body in jobs.items() for step in body.split("      - ")[1:]
                 if "prepare-rust-release-channels.py" in step]
        self.assertEqual(sorted(name for name, _ in steps), ["package", "pointers"])
        read = 'release_date=$(python3 scripts/rust-release-workflow.py release-date --tag "$RELEASE_TAG")'
        for name, step in steps:
            with self.subTest(job=name):
                self.assertIn("set -euo pipefail", step)
                self.assertIn(read, step)
                self.assertIn('--release-date "$release_date"', step)
                self.assertLess(step.index("set -euo pipefail"), step.index(read))
                self.assertLess(step.index(read), step.index("prepare-rust-release-channels.py"))
        # The pointer job reads CHANGELOG.md from the tag checkout before preparing.
        pointers = jobs["pointers"]
        self.assertLess(pointers.index("actions/checkout@"), pointers.index("release-date --tag"))
        changelog = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
        for tag in ("v0.10.0", "v0.9.0"):
            with self.subTest(tag=tag):
                MODULE.extract_release_date(changelog, tag)

    def test_audit_u10_b3_plan_checks_the_stable_heading_date_before_any_build(self):
        # The package and pointer jobs read the heading date only after the
        # native builds; a stable tag without it must stop in the plan job.
        text = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        jobs = dict(re.findall(r"^  ([a-z]+):\n(.*?)(?=^  [a-z]+:|\Z)", text.split("jobs:\n", 1)[1], re.M | re.S))
        steps = [step for step in jobs["plan"].split("      - ")[1:]
                 if 'release-date --tag "$RELEASE_TAG"' in step]
        self.assertEqual(len(steps), 1)
        step = steps[0]
        self.assertIn("if: steps.target.outputs.mode == 'full'", step)
        self.assertIn("PRERELEASE: ${{ steps.target.outputs.prerelease }}", step)
        self.assertIn("set -euo pipefail", step)
        self.assertRegex(step, r'if \[ "\$PRERELEASE" = false \]; then\n\s+python3 scripts/rust-release-workflow\.py release-date')
        self.assertIn("needs: plan", jobs["native"])

    def test_real_archive_verification_caller(self):
        archives = self.archives()
        self.cli("verify-archives", "--directory", archives, "--tag", "v1.0.0")
        (archives / "many-ai-cli-1.0.0-linux-x64.zip").write_bytes(b"changed")
        result = self.cli("verify-archives", "--directory", archives, "--tag", "v1.0.0", ok=False)
        self.assertIn("checksum mismatch", result.stderr)

    def test_partial_mixed_and_unsafe_checksums_rejected(self):
        for kind in ("partial", "mixed", "duplicate", "traversal"):
            directory = self.archives(self.root / kind)
            if kind == "partial":
                (directory / "many-ai-cli-1.0.0-linux-x64.zip").unlink()
            elif kind == "mixed":
                (directory / "many-ai-cli-0.9.0-linux-x64.zip").write_bytes(b"old")
            else:
                path = directory / "SHA256SUMS.txt"
                path.write_text(path.read_text() + (path.read_text().splitlines()[0] if kind == "duplicate" else "a" * 64 + "  ../outside.zip") + "\n")
            with self.subTest(kind=kind), self.assertRaises(ValueError):
                MODULE.verify_archives(directory, "v1.0.0")

    def test_moved_tag_cannot_mix_new_package_metadata_with_signed_old_binaries(self):
        directory = self.archives()
        for path in directory.glob("*.zip"):
            with zipfile.ZipFile(path, "w") as archive:
                archive.writestr("BUILD-RECEIPT.json", json.dumps(dict(build_kind="release", release_tag="v1.0.0", source_sha=SOURCE, build_commit=SOURCE)))
        self.sums(directory)
        self.cli("verify-archives", "--directory", directory, "--tag", "v1.0.0", "--source", SOURCE)
        result = self.cli("verify-archives", "--directory", directory, "--tag", "v1.0.0", "--source", OTHER, ok=False)
        self.assertIn("does not match", result.stderr)

    def test_native_handoff_rejects_old_attempt_and_mixed_source(self):
        names = MODULE.artifact_names(SOURCE, "19", "2")
        artifacts = [{"name": name, "expired": False} for name in names]
        MODULE.check_native_artifacts(artifacts, SOURCE, "19", "2")
        for replacement in (names[0].replace("attempt-2", "attempt-1"), names[0].replace(SOURCE, OTHER)):
            mixed = [{"name": replacement}] + artifacts[1:]
            with self.subTest(replacement=replacement), self.assertRaises(ValueError):
                MODULE.check_native_artifacts(mixed, SOURCE, "19", "2")
        with self.assertRaises(ValueError):
            MODULE.check_native_artifacts(artifacts + artifacts[:1], SOURCE, "19", "2")

    def test_exact_source_ci_latest_failure_is_not_hidden(self):
        passed = dict(head_sha=SOURCE, event="push", status="completed", conclusion="success", run_number=1, run_attempt=1, **TRUSTED)
        MODULE.check_source_ci([passed], SOURCE, REPO, TAG)
        for latest in (dict(passed, run_attempt=2, conclusion="failure"), dict(passed, run_number=2, status="in_progress")):
            with self.subTest(latest=latest), self.assertRaises(ValueError):
                MODULE.check_source_ci([passed, latest], SOURCE, REPO, TAG)
        with self.assertRaises(ValueError):
            MODULE.check_source_ci([dict(passed, head_sha=OTHER)], SOURCE, REPO, TAG)

    def test_source_ci_ignores_pull_request_runs_anyone_can_open_at_the_tag_commit(self):
        passed = dict(head_sha=SOURCE, event="push", status="completed", conclusion="success", run_number=1, run_attempt=1, **TRUSTED)
        fork = dict(passed, event="pull_request", head_repository={"full_name": "someone/fork"}, head_branch="topic", run_number=2)
        # A later fork run, whatever its state, neither blocks the release nor replaces the push result.
        for state in (dict(status="completed", conclusion="action_required"), dict(status="queued", conclusion=None),
                      dict(status="completed", conclusion="failure")):
            with self.subTest(state=state):
                MODULE.check_source_ci([passed, dict(fork, **state)], SOURCE, REPO, TAG)
        failed = dict(passed, conclusion="failure")
        for mask in (dict(fork, conclusion="success"), dict(fork, head_repository={"full_name": REPO}, conclusion="success")):
            with self.subTest(mask=mask), self.assertRaisesRegex(ValueError, "unsuccessful"):
                MODULE.check_source_ci([failed, mask], SOURCE, REPO, TAG)
        # Pushes outside the release branches or from another repository do not count either.
        for other in (dict(passed, head_branch="topic"), dict(passed, head_repository={"full_name": "someone/fork"})):
            with self.subTest(other=other), self.assertRaises(MODULE.SourceCiPending):
                MODULE.check_source_ci([other], SOURCE, REPO, TAG)
        for branch in ("develop", "release/1.0", "hotfix/1.0.1"):
            MODULE.check_source_ci([dict(passed, head_branch=branch)], SOURCE, REPO, TAG)
        MODULE.check_source_ci([dict(passed, head_repository={"full_name": "Owner/Repo"})], SOURCE, REPO, TAG)

    def test_tag_push_run_cannot_stand_in_for_a_branch_push_run(self):
        branch = dict(head_sha=SOURCE, event="push", status="completed", conclusion="success", run_number=1, run_attempt=1, **TRUSTED)
        tag_run = dict(branch, head_branch=TAG, run_number=2)
        MODULE.check_source_ci([branch, tag_run], SOURCE, REPO, TAG)
        with self.assertRaisesRegex(ValueError, "unsuccessful"):
            MODULE.check_source_ci([dict(branch, conclusion="failure"), tag_run], SOURCE, REPO, TAG)
        with self.assertRaises(MODULE.SourceCiPending):
            MODULE.check_source_ci([tag_run], SOURCE, REPO, TAG)
        with self.assertRaisesRegex(ValueError, "unsuccessful"):
            MODULE.check_source_ci([branch, dict(tag_run, conclusion="failure")], SOURCE, REPO, TAG)

    def test_tag_triggered_scan_pending_is_polled_until_latest_result(self):
        now, sleeps, calls = [0], [], []
        passed = dict(head_sha=SOURCE, event="push", status="completed", conclusion="success", run_number=10, run_attempt=1, **TRUSTED)
        pending = dict(passed, status="in_progress", conclusion=None, run_number=11, head_branch=TAG)
        def fetch(workflow):
            calls.append(workflow)
            if workflow == "secret-scan.yml":
                return [passed, pending if not sleeps else dict(pending, status="completed", conclusion="success")]
            return [passed]
        def sleep(seconds):
            sleeps.append(seconds)
            now[0] += seconds
        MODULE.wait_source_ci(fetch, SOURCE, REPO, TAG, timeout=60, interval=15, clock=lambda: now[0], sleep=sleep)
        self.assertEqual(sleeps, [15])
        self.assertEqual(calls.count("secret-scan.yml"), 2)

    def test_ci_polling_never_reuses_old_green_or_retries_completed_failure(self):
        now, sleeps = [0], []
        passed = dict(head_sha=SOURCE, event="push", status="completed", conclusion="success", run_number=10, run_attempt=1, **TRUSTED)
        failed = dict(passed, conclusion="failure", run_number=11)
        def sleep(seconds):
            sleeps.append(seconds)
            now[0] += seconds
        with self.assertRaisesRegex(ValueError, "unsuccessful"):
            MODULE.wait_source_ci(lambda _: [passed, failed], SOURCE, REPO, TAG, clock=lambda: now[0], sleep=sleep)
        self.assertEqual(sleeps, [])
        pending = dict(failed, status="queued", conclusion=None)
        with self.assertRaisesRegex(ValueError, "timed out"):
            MODULE.wait_source_ci(lambda _: [passed, pending], SOURCE, REPO, TAG, timeout=30, interval=10, clock=lambda: now[0], sleep=sleep)
        self.assertEqual(sleeps, [10, 10, 10])

    def test_ci_polling_timeout_includes_api_time_and_transport_failure_is_final(self):
        now = [0]
        def fetch(_):
            now[0] += 20
            return []
        def never_sleep(_):
            self.fail("deadline expired during API calls; no further sleep is allowed")
        with self.assertRaisesRegex(ValueError, "timed out"):
            MODULE.wait_source_ci(fetch, SOURCE, REPO, TAG, timeout=30, clock=lambda: now[0], sleep=never_sleep)
        def transport_failure(_):
            raise ValueError("transport failed")
        with self.assertRaisesRegex(ValueError, "transport failed"):
            MODULE.wait_source_ci(transport_failure, SOURCE, REPO, TAG, sleep=never_sleep)

    def test_asset_preflight_has_no_output_on_partial_or_candidate(self):
        bundle = self.archives()
        receipt = bundle / "PACKAGE-RECEIPT.json"
        receipt.write_text(json.dumps(dict(build_kind="release", release_tag="v1.0.0", build_commit=SOURCE, release_ready=False)))
        packages = self.root / "linux"
        packages.mkdir()
        output = self.root / "output"
        with self.assertRaises(ValueError):
            MODULE.prepare_assets(bundle, packages, output, "v1.0.0")
        self.assertFalse(output.exists())
        (packages / "many-ai-cli-1.0.0-linux-x64.deb").write_bytes(b"deb")
        (packages / "many-ai-cli-1.0.0-1.x86_64.rpm").write_bytes(b"rpm")
        receipt.write_text(json.dumps(dict(build_kind="candidate", release_tag="v1.0.0", build_commit=SOURCE, release_ready=False)))
        with self.assertRaises(ValueError):
            MODULE.prepare_assets(bundle, packages, output, "v1.0.0")
        self.assertFalse(output.exists())
        receipt.write_text(json.dumps(dict(build_kind="release", release_tag="v1.0.0", build_commit=SOURCE, release_ready=False)))
        self.cli("prepare-assets", "--bundle", bundle, "--packages", packages, "--output", output, "--tag", "v1.0.0")
        self.assertEqual(len(list(output.iterdir())), 6)
        for path in output.iterdir():
            origin = bundle / path.name if path.suffix == ".zip" else packages / path.name
            self.assertEqual(path.read_bytes(), origin.read_bytes())

    def test_prerelease_assets_skip_linux_containers(self):
        bundle = self.archives(tag="v1.0.0-rc.1")
        (bundle / "PACKAGE-RECEIPT.json").write_text(json.dumps(dict(build_kind="release", release_tag="v1.0.0-rc.1", build_commit=SOURCE, release_ready=False)))
        packages = self.root / "empty"
        packages.mkdir()
        output = self.root / "assets"
        MODULE.prepare_assets(bundle, packages, output, "v1.0.0-rc.1")
        self.assertEqual(len(list(output.iterdir())), 4)

    def test_checksum_and_signed_handoff_real_callers(self):
        assets = self.archives(tag="v1.0.0-rc.1")
        (assets / "SHA256SUMS.txt").unlink()
        for path in list(assets.iterdir()):
            document = Path(str(path) + ".spdx.json")
            document.write_text(json.dumps({"spdxVersion": "SPDX-2.3", "creationInfo": {}, "packages": []}))
            MODULE.complete_sbom(path, document, "v1.0.0-rc.1")
        self.cli("checksums", "--directory", assets, "--tag", "v1.0.0-rc.1")
        for name in ("SHA256SUMS.txt.sig", "SHA256SUMS.txt.pem"):
            (assets / name).write_bytes(b"synthetic signature; not cryptographic verification")
        self.cli("verify-assets", "--directory", assets, "--tag", "v1.0.0-rc.1")
        next(assets.glob("*.spdx.json")).write_bytes(b"changed")
        self.cli("verify-assets", "--directory", assets, "--tag", "v1.0.0-rc.1", ok=False)

    def test_wrong_sbom_pair_fails_before_checksum_creation(self):
        assets = self.archives(tag="v1.0.0-rc.1")
        (assets / "SHA256SUMS.txt").unlink()
        for path in list(assets.iterdir()):
            Path(str(path) + ".spdx.json").write_text(json.dumps({"spdxVersion": "SPDX-2.3", "packages": [{"name": path.name}]}))
        sbom = next(assets.glob("*.spdx.json"))
        sbom.rename(assets / "many-ai-cli-wrong.zip.spdx.json")
        with self.assertRaises(ValueError):
            MODULE.checksum_assets(assets, "v1.0.0-rc.1")
        self.assertFalse((assets / "SHA256SUMS.txt").exists())

    def test_sbom_for_another_payload_cannot_be_signed_as_current_distribution(self):
        assets = self.archives(tag="v1.0.0-rc.1")
        (assets / "SHA256SUMS.txt").unlink()
        for path in list(assets.iterdir()):
            document = Path(str(path) + ".spdx.json")
            document.write_text(json.dumps({"spdxVersion": "SPDX-2.3", "creationInfo": {}, "packages": []}))
            MODULE.complete_sbom(path, document, "v1.0.0-rc.1")
        first = next(assets.glob("*.spdx.json"))
        data = json.loads(first.read_text())
        data["packages"][0]["checksums"][0]["checksumValue"] = "b" * 64
        first.write_text(json.dumps(data))
        with self.assertRaisesRegex(ValueError, "does not bind"):
            MODULE.checksum_assets(assets, "v1.0.0-rc.1")
        self.assertFalse((assets / "SHA256SUMS.txt").exists())

    def test_payload_must_match_the_digests_recorded_before_the_sbom_job(self):
        tag = "v1.0.0-rc.1"
        payload = self.archives(tag=tag)
        (payload / "SHA256SUMS.txt").unlink()
        record = self.root / "payload-sums.txt"
        record.write_text("".join(f"{MODULE.digest(p)}  {p.name}\n" for p in sorted(payload.iterdir())), encoding="utf-8")
        MODULE.verify_payload(payload, record, tag)
        self.cli("verify-payload", "--directory", payload, "--sums", record, "--tag", tag)
        changed = next(payload.glob("*linux-x64.zip"))
        original = changed.read_bytes()
        changed.write_bytes(original + b"syft")
        with self.assertRaisesRegex(ValueError, "changed after the package job"):
            MODULE.verify_payload(payload, record, tag)
        self.cli("verify-payload", "--directory", payload, "--sums", record, "--tag", tag, ok=False)
        changed.write_bytes(original)
        extra = payload / "many-ai-cli-extra.zip"
        extra.write_bytes(b"extra")
        with self.assertRaisesRegex(ValueError, "differs from the set"):
            MODULE.verify_payload(payload, record, tag)
        extra.unlink()
        changed.unlink()
        with self.assertRaisesRegex(ValueError, "differs from the set"):
            MODULE.verify_payload(payload, record, tag)

    def test_real_shallow_tagless_checkout_cannot_feed_the_formal_packer(self):
        # Git fixtures live only in our temporary directory. They never change
        # the source checkout, its index, refs, hooks or user configuration.
        origin = self.root / "origin"
        clone = self.root / "shallow"
        hooks = self.root / "empty-hooks"
        hooks.mkdir()
        def git(*args, cwd=self.root, ok=True):
            command = ["git", "-c", f"core.hooksPath={hooks}", "-c", "user.name=Fixture", "-c", "user.email=fixture@example.com", *map(str, args)]
            result = subprocess.run(command, cwd=cwd, text=True, capture_output=True, timeout=30)
            self.assertEqual(result.returncode == 0, ok, result.stdout + result.stderr)
            return result
        git("init", "--initial-branch=main", origin)
        (origin / "source.txt").write_text("synthetic source\n")
        git("add", "source.txt", cwd=origin)
        git("commit", "-m", "Synthetic release source", cwd=origin)
        git("tag", "v1.0.0", cwd=origin)
        git("clone", "--depth=1", "--no-tags", origin.as_uri(), clone)
        rejected = git("rev-parse", "--verify", "refs/tags/v1.0.0^{commit}", cwd=clone, ok=False)
        self.assertIn("fatal", rejected.stderr)
        git("fetch", "--unshallow", "--tags", "origin", cwd=clone)
        self.assertEqual(git("rev-parse", "--verify", "refs/tags/v1.0.0^{commit}", cwd=clone).stdout, git("rev-parse", "HEAD", cwd=clone).stdout)
        workflow = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        package = workflow.split("  package:\n", 1)[1].split("  sign:\n", 1)[0]
        checkout = package.split("      - uses: actions/checkout@", 1)[1].split("      - ", 1)[0]
        self.assertIn("fetch-depth: 0", checkout)

    def test_stable_pointer_refuses_prerelease_before_any_api(self):
        class NoAPI:
            def api(self, *args, **kwargs):
                raise AssertionError("unexpected API access")
        for publisher in (MODULE.publish_homebrew, MODULE.publish_winget):
            with self.subTest(publisher=publisher), self.assertRaises(ValueError):
                publisher(self.root, "v1.0.0-rc.1", NoAPI())

    def test_linux_binary_or_notice_changes_are_rejected_after_package_readback(self):
        expected, deb, rpm = (self.root / name for name in ("expected", "deb", "rpm"))
        for directory in (expected, deb, rpm):
            for name in ("bin/many-ai-cli", "bin/many-ai-cli-launcher", "share/doc/many-ai-cli/LICENSE"):
                target = directory / "usr" / name
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(name.encode())
        # The CI operation is Linux-only. Synthetic Windows hosts cannot expose
        # Unix executable bits, so model only that independent mode observation.
        original = Path.stat
        def observed_stat(path, *args, **kwargs):
            value = original(path, *args, **kwargs)
            if path.name in ("many-ai-cli", "many-ai-cli-launcher") and path.parent.name == "bin":
                values = list(value)
                values[0] = (values[0] & ~0o777) | 0o755
                return type(value)(values)
            return value
        with patch.object(Path, "stat", observed_stat):
            MODULE.verify_linux_payloads(expected, deb, rpm)
            (rpm / "usr/share/doc/many-ai-cli/LICENSE").write_bytes(b"lost notice")
            with self.assertRaisesRegex(ValueError, "differ"):
                MODULE.verify_linux_payloads(expected, deb, rpm)

    def test_rpm_build_id_links_are_allowed_only_for_the_shipped_binaries(self):
        expected, deb, rpm = (self.root / name for name in ("expected", "deb", "rpm"))
        for directory in (expected, deb, rpm):
            for name in ("bin/many-ai-cli", "bin/many-ai-cli-launcher", "share/doc/many-ai-cli/LICENSE"):
                target = directory / "usr" / name
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(name.encode())
        build_id_dir = rpm / "usr/lib/.build-id/ab"
        build_id_dir.mkdir(parents=True)
        build_id_link = build_id_dir / ("c" * 38)
        try:
            build_id_link.symlink_to("../../../bin/many-ai-cli")
        except (OSError, NotImplementedError):
            self.skipTest("symlink creation unavailable")

        original = Path.stat
        def observed_stat(path, *args, **kwargs):
            value = original(path, *args, **kwargs)
            if path.name in ("many-ai-cli", "many-ai-cli-launcher") and path.parent.name == "bin":
                values = list(value)
                values[0] = (values[0] & ~0o777) | 0o755
                return type(value)(values)
            return value
        with patch.object(Path, "stat", observed_stat):
            MODULE.verify_linux_payloads(expected, deb, rpm)
            unexpected = rpm / "usr/share/doc/many-ai-cli/LICENSE-link"
            unexpected.symlink_to("LICENSE")
            with self.assertRaisesRegex(ValueError, "symlink"):
                MODULE.verify_linux_payloads(expected, deb, rpm)

    def test_rpm_build_id_links_written_by_rpm_resolve_from_the_filesystem_root(self):
        # rpm writes `../../../../usr/bin/x` (observed in the v0.10.0 release run):
        # the fourth `..` leaves /usr and the path re-enters it.
        expected, deb, rpm = (self.root / name for name in ("expected", "deb", "rpm"))
        for directory in (expected, deb, rpm):
            for name in ("bin/many-ai-cli", "bin/many-ai-cli-launcher", "share/doc/many-ai-cli/LICENSE"):
                target = directory / "usr" / name
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(name.encode())
        build_id_dir = rpm / "usr/lib/.build-id/9c"
        build_id_dir.mkdir(parents=True)
        try:
            (build_id_dir / ("a" * 38)).symlink_to("../../../../usr/bin/many-ai-cli-launcher")
        except (OSError, NotImplementedError):
            self.skipTest("symlink creation unavailable")

        original = Path.stat
        def observed_stat(path, *args, **kwargs):
            value = original(path, *args, **kwargs)
            if path.name in ("many-ai-cli", "many-ai-cli-launcher") and path.parent.name == "bin":
                values = list(value)
                values[0] = (values[0] & ~0o777) | 0o755
                return type(value)(values)
            return value
        with patch.object(Path, "stat", observed_stat):
            MODULE.verify_linux_payloads(expected, deb, rpm)
            (build_id_dir / ("b" * 38)).symlink_to("../../../../etc/passwd")
            with self.assertRaisesRegex(ValueError, "symlink"):
                MODULE.verify_linux_payloads(expected, deb, rpm)

    def test_distribution_sbom_root_binds_opaque_payload_without_runtime_claim(self):
        asset = self.root / "many-ai-cli-1.0.0-linux-x64.deb"
        asset.write_bytes(b"synthetic container")
        document = self.root / "distribution.spdx.json"
        document.write_text(json.dumps({"spdxVersion": "SPDX-2.3", "SPDXID": "SPDXRef-DOCUMENT", "creationInfo": {"creators": ["Tool: synthetic-syft"]}, "packages": []}))
        self.cli("complete-sbom", "--asset", asset, "--document", document, "--tag", "v1.0.0")
        data = json.loads(document.read_text())
        self.assertEqual(data["packages"][0]["checksums"][0]["checksumValue"], hashlib.sha256(asset.read_bytes()).hexdigest())
        self.assertEqual(data["packages"][0]["licenseConcluded"], "NOASSERTION")
        self.assertIn("do not assert complete runtime", data["packages"][0]["sourceInfo"])

    def test_homebrew_existing_identical_payload_is_idempotent(self):
        (self.root / "homebrew").mkdir()
        (self.root / "homebrew" / "many-ai-cli.rb").write_bytes(b"synthetic cask\n")
        calls = []
        class FakeAPI:
            def api(self, endpoint, method="GET", payload=None):
                calls.append((endpoint, method, payload))
                return {"sha": SOURCE, "content": base64.b64encode(b"synthetic cask\n").decode()}
        MODULE.publish_homebrew(self.root, "v1.0.0", FakeAPI())
        self.assertEqual(len(calls), 1)

    def test_homebrew_update_uses_existing_sha_and_only_the_generated_cask(self):
        (self.root / "homebrew").mkdir()
        (self.root / "homebrew" / "many-ai-cli.rb").write_bytes(b"new synthetic cask\n")
        calls = []
        class FakeAPI:
            def api(self, endpoint, method="GET", payload=None):
                calls.append((endpoint, method, payload))
                return {"sha": SOURCE, "content": base64.b64encode(b"old cask\n").decode()}
        MODULE.publish_homebrew(self.root, "v1.0.0", FakeAPI())
        self.assertEqual(calls[-1][1], "PUT")
        self.assertEqual(calls[-1][2]["sha"], SOURCE)
        self.assertEqual(base64.b64decode(calls[-1][2]["content"]), b"new synthetic cask\n")

    def test_audit_u10_b1_homebrew_never_moves_back_to_an_older_tag(self):
        (self.root / "homebrew").mkdir()
        (self.root / "homebrew" / "many-ai-cli.rb").write_bytes(b'cask "many-ai-cli" do\n  version "1.0.0"\nend\n')
        for published, allowed in (("1.0.1", False), ("1.1.0", False), ("2.0.0", False),
                                   ("0.9.9", True), ("0.10.0", True)):
            calls = []
            class FakeAPI:
                def api(self, endpoint, method="GET", payload=None):
                    calls.append((endpoint, method, payload))
                    return {"sha": SOURCE, "content": base64.b64encode(
                        f'cask "many-ai-cli" do\n  version "{published}"\nend\n'.encode()).decode()}
            with self.subTest(published=published):
                if allowed:
                    MODULE.publish_homebrew(self.root, "v1.0.0", FakeAPI())
                    self.assertEqual(calls[-1][1], "PUT")
                else:
                    with self.assertRaisesRegex(ValueError, "newer version"):
                        MODULE.publish_homebrew(self.root, "v1.0.0", FakeAPI())
                    self.assertEqual([c[1] for c in calls], ["GET"])

    def test_winget_update_is_scoped_and_never_force_pushes(self):
        (self.root / "winget").mkdir()
        for tail in ("", ".installer", ".locale.en-US"):
            (self.root / "winget" / f"ishizakahiroshi.many-ai-cli{tail}.yaml").write_text("synthetic manifest\n")
        for existing in (False, True):
            calls = []
            class FakeAPI:
                def api(self, endpoint, method="GET", payload=None):
                    calls.append((endpoint, method, payload))
                    if endpoint.endswith("/merge-upstream"):
                        return {}
                    if endpoint.endswith("/git/ref/heads/master"):
                        return {"object": {"sha": SOURCE}}
                    if "/git/matching-refs/" in endpoint:
                        return [{"ref": "refs/heads/many-ai-cli-1.0.0", "object": {"sha": SOURCE}}] if existing else []
                    if endpoint.endswith("/git/commits/" + SOURCE):
                        return {"tree": {"sha": "oldtree"}}
                    if endpoint.endswith("/git/trees"):
                        return {"sha": "newtree"}
                    if endpoint.endswith("/git/commits"):
                        return {"sha": OTHER}
                    if "/pulls?" in endpoint:
                        return [{"state": "closed", "merged_at": "synthetic-date"}] if existing else []
                    return {}
            MODULE.publish_winget(self.root, "v1.0.0", FakeAPI())
            tree = next(payload for endpoint, _, payload in calls if endpoint.endswith("/git/trees"))
            self.assertEqual(len(tree["tree"]), 3)
            self.assertTrue(all(e["path"].startswith("manifests/i/ishizakahiroshi/many-ai-cli/1.0.0/") for e in tree["tree"]))
            writes = [(endpoint, method, payload) for endpoint, method, payload in calls if "/git/refs" in endpoint]
            self.assertEqual(len(writes), 1)
            if existing:
                self.assertEqual(writes[0][1], "PATCH")
                self.assertIs(writes[0][2]["force"], False)
                self.assertFalse(any(method == "POST" and endpoint.endswith("/pulls") for endpoint, method, _ in calls))
            else:
                self.assertEqual(writes[0][2]["ref"], "refs/heads/many-ai-cli-1.0.0")
                self.assertTrue(any(method == "POST" and endpoint.endswith("/pulls") for endpoint, method, _ in calls))

    def test_workflow_uses_uncredentialed_single_native_caller_and_signed_reruns(self):
        text = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        jobs = dict(re.findall(r"^  ([a-z]+):\n(.*?)(?=^  [a-z]+:|\Z)", text.split("jobs:\n", 1)[1], re.M | re.S))
        self.assertIn("--release-tag", jobs["native"])
        self.assertEqual(jobs["native"].count("scripts/rust-candidate-ci.py"), 2)  # mutually exclusive native shells
        self.assertEqual(jobs["native"].count("target:"), 4)
        for name in ("native", "package", "sbom", "assemble"):
            self.assertNotRegex(jobs[name], r"secrets\.(?:NPM_TOKEN|PUBLISH_GITHUB_TOKEN)")
            self.assertNotIn("id-token: write", jobs[name])
        # Syft runs only in the sbom job, from a tarball checked against a pinned
        # SHA-256; the signed bytes are bound to the package job's output (U41).
        self.assertNotIn("sbom-action", text)
        for name, body in jobs.items():
            if name != "sbom":
                self.assertNotRegex(body, r"syft (?:scan|version)|\$RUNNER_TEMP/syft", name)
        self.assertRegex(jobs["sbom"], r"SYFT_SHA256: [0-9a-f]{64}\n")
        self.assertIn('| sha256sum --check --strict', jobs["sbom"])
        self.assertNotIn("secrets.", jobs["sbom"])
        self.assertIn("payload_sums: ${{ steps.payload.outputs.sums }}", jobs["package"])
        self.assertIn("rust-release-payload-", jobs["package"])
        self.assertNotIn("rust-release-unsigned-", jobs["package"])
        self.assertIn("needs: [plan, package, sbom]", jobs["assemble"])
        self.assertIn("verify-payload", jobs["assemble"])
        self.assertIn("rust-release-workflow.py checksums", jobs["assemble"])
        self.assertIn("rust-release-unsigned-", jobs["assemble"])
        self.assertIn("needs: [plan, package, assemble]", jobs["sign"])
        self.assertIn("PAYLOAD_SUMS: ${{ needs.package.outputs.payload_sums }}", jobs["sign"])
        self.assertLess(jobs["sign"].index('grep -Fqx -- "$line" SHA256SUMS.txt'), jobs["sign"].index("cosign sign-blob"))
        # The source CI gate judges push runs of this repository only (U42).
        self.assertIn('check-source-ci --repository "$GITHUB_REPOSITORY" --source "$SOURCE_SHA" --tag "$RELEASE_TAG"', jobs["plan"])
        for name in ("sign", "publish", "canonical", "npm", "pointers"):
            self.assertNotRegex(jobs[name], r"cargo\s+(?:build|run)|rust-candidate-ci\.py|package-rust-candidates\.py")
        self.assertIn("cosign verify-blob", jobs["canonical"])
        self.assertIn("scripts/stage-npm-from-release.mjs ../.canonical", jobs["npm"])
        self.assertIn("ref: ${{ needs.plan.outputs.source_sha }}", jobs["npm"])
        self.assertIn("working-directory: .release-tag", jobs["npm"])
        self.assertNotIn("scripts/stage-npm-binaries.mjs", text)
        for step in text.split("      - ")[1:]:
            if "NODE_AUTH_TOKEN:" in step or "GH_TOKEN: ${{ secrets.PUBLISH_GITHUB_TOKEN }}" in step:
                self.assertNotRegex(step, r"bun (?:install|run)|npm install|cargo |apt-get|uses:")
        # upload-artifact v4 uploads nothing from a dot folder unless
        # include-hidden-files is set; the sbom job stopped v0.10.0-rc.1 so.
        for step in text.split("      - ")[1:]:
            if "actions/upload-artifact@" in step and re.search(r"^\s+path: \.", step, re.M):
                self.assertIn("include-hidden-files: true", step, step.splitlines()[0])
        # npm publishes through Trusted Publishing: no npm key anywhere, the job
        # sits behind the approved `release` environment, and setup-node writes
        # no .npmrc token placeholder (U36).
        self.assertNotRegex(text, r"NPM_TOKEN|NODE_AUTH_TOKEN|registry-url:")
        self.assertIn("environment: release", jobs["npm"])
        self.assertIn("id-token: write", jobs["npm"])
        self.assertNotIn("secrets.", jobs["npm"])
        self.assertRegex(jobs["npm"], r"node-version: '24\.\d+\.\d+'")
        self.assertIn("11.15.0 or later required", jobs["npm"])
        self.assertLess(jobs["npm"].index("11.15.0 or later required"), jobs["npm"].index("scripts/publish-npm.sh"))
        stager = (ROOT / "scripts/publish-npm.mjs").read_text(encoding="utf-8")
        self.assertIn("['stage', 'publish',", stager)
        self.assertNotIn("run(['publish',", stager)

    def test_audit_n39_n40_n41_reruns_notes_and_token_check_are_bound_to_the_tag_and_the_environment(self):
        text = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        jobs = dict(re.findall(r"^  ([a-z]+):\n(.*?)(?=^  [a-z]+:|\Z)", text.split("jobs:\n", 1)[1], re.M | re.S))
        # N39: a manual run is refused before anything is checked out unless it
        # was started at the tag, and every job that follows the plan, a
        # channel rerun included, checks out the tag commit.
        guard = "github.event_name == 'workflow_dispatch' && github.ref != format('refs/tags/{0}', inputs.tag)"
        self.assertIn(guard, jobs["plan"])
        self.assertLess(jobs["plan"].index(guard), jobs["plan"].index("actions/checkout@"))
        pinned = "ref: ${{ needs.plan.outputs.source_sha }}"
        for name, body in jobs.items():
            if name == "plan":
                continue
            checkouts = [step for step in body.split("      - ")[1:] if "actions/checkout@" in step]
            self.assertTrue(checkouts or name == "native", name)
            for step in checkouts:
                self.assertIn(pinned, step, name)
        self.assertNotRegex(jobs["npm"], r"\bcp scripts/")
        self.assertNotIn("GITHUB_SHA", jobs["npm"])
        # N41: the published notes are written by the publish job from the tag
        # checkout; no notes artifact crosses the SBOM job.
        self.assertNotIn("release-notes-", text)
        self.assertNotRegex(text, r"download-artifact[^\n]*\n(?:[^\n]*\n){0,3}[^\n]*notes")
        notes = 'rust-release-workflow.py notes --tag "$RELEASE_TAG" --output "$RUNNER_TEMP/release-notes.md"'
        self.assertIn(notes, jobs["publish"])
        self.assertIn('--notes-file "$RUNNER_TEMP/release-notes.md"', jobs["publish"])
        self.assertLess(jobs["publish"].index(notes), jobs["publish"].index("gh release create"))
        # N40: the token's scopes are checked where the token is: in the
        # pointers job, inside the release environment, before it is used.
        self.assertIn("environment: release", jobs["pointers"])
        self.assertLess(jobs["pointers"].index("x-oauth-scopes"), jobs["pointers"].index("publish-pointer"))
        validate = (ROOT / ".github/workflows/validate.yml").read_text(encoding="utf-8")
        self.assertNotIn("secrets.PUBLISH_GITHUB_TOKEN", validate)
        for workflow in (ROOT / ".github/workflows").glob("*.yml"):
            if workflow.name != "release.yml":
                self.assertNotIn("secrets.PUBLISH_GITHUB_TOKEN", workflow.read_text(encoding="utf-8"), workflow.name)


if __name__ == "__main__":
    unittest.main()
