"""Exercise one local import lease across acquisition, cleanup and restart."""

from contextlib import chdir, contextmanager, redirect_stderr
from io import StringIO
import json
from pathlib import Path
import socket
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from scripts import import_worker_lease as leases
from scripts.check_preview_compose import LocalDocker


ENGINE = b"synthetic-engine"
WORKER = b"a" * 64


def mounts(slot: Path) -> bytes:
    return json.dumps([{"Type": "bind", "Source": str(slot), "Destination": "/ipc", "RW": False}]).encode()


class ImportWorkerLeaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.state = Path(self.enterContext(TemporaryDirectory()))
        self.engine = LocalDocker("1000:1000", "unix:///test/docker.sock")
        self.output = self.enterContext(patch.object(leases.subprocess, "check_output"))
        self.run = self.enterContext(patch.object(leases.subprocess, "run"))
        self.output.side_effect = [ENGINE, ENGINE, b""]

    def observed(self, lease: leases.ImportWorkerLease) -> bytes:
        return WORKER + b" " + lease.name.encode("ascii")

    def test_reopen_reaps_the_owned_worker_and_discards_its_stale_socket(self) -> None:
        with leases.open_import_lease(self.state, self.engine) as first:
            with self.assertRaisesRegex(leases.LeaseError, "already owns"):
                self.enterContext(leases.open_import_lease(self.state, self.engine))
            first.slot.mkdir(mode=0o700)
            with socket.socket(socket.AF_UNIX) as socket_file, chdir(first.slot):
                socket_file.bind("job.sock")
        self.output.side_effect = [ENGINE, ENGINE, self.observed(first), mounts(first.slot)]
        messages = StringIO()
        with redirect_stderr(messages), leases.open_import_lease(self.state, self.engine) as reopened:
            self.assertEqual(reopened.name, first.name)
            self.assertFalse(reopened.slot.exists())
            self.run.assert_called_once_with(
                ["docker", "rm", "--force", WORKER.decode()], capture_output=True,
                timeout=leases.CONTAINER_CLEANUP_TIMEOUT, check=True,
                env=reopened.environment, pass_fds=(reopened.lock_fd,),
            )
        self.assertIn("Recovered an interrupted import worker", messages.getvalue())

    def test_worker_records_the_slot_before_provisioning_and_reaps_afterward(self) -> None:
        @contextmanager
        def simulated_slot(image, slot, *, env, provision):
            self.assertEqual(image, "sha256:synthetic")
            self.assertEqual(slot.stat().st_mode & 0o777, 0o700)
            self.assertEqual(env["DOCKER_HOST"], self.engine.endpoint)
            with provision([image]) as container:
                self.assertEqual(container, WORKER.decode())
                yield slot / "job.sock"

        with leases.open_import_lease(self.state, self.engine) as lease, \
             patch.object(leases, "isolated_worker_slot", side_effect=simulated_slot):
            admission = leases.MemoryAdmission(73)
            limits = "134217728 134217728 1000000000 32\n"
            self.output.side_effect = [
                ENGINE, WORKER, limits, "134217728\n", ENGINE, self.observed(lease), mounts(lease.slot),
            ]
            with lease.worker("sha256:synthetic", admission=admission) as endpoint:
                self.assertEqual(endpoint, lease.slot / "job.sock")
                create, limits_inspect, label_inspect = self.output.call_args_list[-3:]
                self.assertEqual(create.args[0][1], "create")
                self.assertIn(f"{leases.LABEL}={lease.directory.name}", create.args[0])
                self.assertEqual(create.kwargs["pass_fds"], (lease.lock_fd, admission.lock_fd))
                self.assertIn(admission.container_args()[1], create.args[0])
                self.assertEqual(limits_inspect.args[0][-1], WORKER.decode())
                self.assertEqual(label_inspect.args[0][-1], WORKER.decode())
                self.run.assert_not_called()
            self.assertFalse(lease.slot.exists())
            self.run.assert_called_once()

            self.output.side_effect = [ENGINE, WORKER, "0 0 0 0", ENGINE, self.observed(lease), mounts(lease.slot)]
            with self.assertRaisesRegex(AssertionError, "resource limits differ"):
                self.enterContext(lease.worker("sha256:synthetic", admission=admission))
            self.assertFalse(lease.slot.exists())
            self.assertEqual(self.run.call_args.args[0][-1], WORKER.decode())

            self.output.side_effect = [ENGINE, b"invalid", ENGINE, b""]
            with self.assertRaisesRegex(leases.LeaseError, "full import worker ID"):
                self.enterContext(lease.worker("sha256:synthetic", admission=admission))

    def test_refuses_ambiguous_identity_wrong_mount_and_failed_cleanup(self) -> None:
        with leases.open_import_lease(self.state, self.engine) as lease:
            lease.slot.mkdir(mode=0o700)
            for listing in [b"short", b"short " + lease.name.encode(), WORKER + b" other"]:
                self.output.side_effect = [ENGINE, listing]
                with self.assertRaisesRegex(leases.LeaseError, "ambiguous"):
                    lease.recover()
            self.output.side_effect = [ENGINE, self.observed(lease), mounts(self.state)]
            with self.assertRaisesRegex(AssertionError, "only mount"):
                lease.recover()
            self.run.assert_not_called()
            self.output.side_effect = [ENGINE, self.observed(lease), mounts(lease.slot)]
            self.run.side_effect = subprocess.TimeoutExpired("docker rm", 5)
            with self.assertRaises(subprocess.TimeoutExpired):
                lease.recover()
            self.assertTrue(lease.slot.is_dir())
        self.output.side_effect = [ENGINE, ENGINE, self.observed(lease), mounts(lease.slot)]
        with self.assertRaisesRegex(leases.LeaseError, "Could not confirm removal"):
            self.enterContext(leases.open_import_lease(self.state, self.engine))
        self.assertTrue(lease.slot.is_dir())

    def test_refuses_changed_engine_and_preserves_unknown_slot_contents(self) -> None:
        with leases.open_import_lease(self.state, self.engine) as lease:
            self.output.side_effect = [b"changed"]
            with self.assertRaisesRegex(leases.LeaseError, "changed"):
                lease.recover()
            lease.slot.mkdir(mode=0o700)
            (lease.slot / "job.sock").touch()
            self.output.side_effect = [ENGINE, b""]
            with self.assertRaisesRegex(leases.LeaseError, "unexpected file"):
                lease.recover()
        self.output.side_effect = [b"different", b"different"]
        with self.assertRaisesRegex(leases.LeaseError, "Reopen the Docker engine"):
            self.enterContext(leases.open_import_lease(self.state, self.engine))
        self.run.assert_not_called()

    def test_requires_a_private_unambiguous_record_and_engine(self) -> None:
        self.state.chmod(0o755)
        with self.assertRaisesRegex(leases.LeaseError, "must be private"):
            self.enterContext(leases.open_import_lease(self.state, self.engine))
        self.state.chmod(0o700)
        self.output.side_effect = subprocess.TimeoutExpired("docker info", 5)
        with self.assertRaisesRegex(leases.LeaseError, "Start the local Docker engine"):
            self.enterContext(leases.open_import_lease(self.state, self.engine))
        self.output.side_effect = [b""]
        with self.assertRaisesRegex(leases.LeaseError, "engine identity"):
            self.enterContext(leases.open_import_lease(self.state, self.engine))
        (self.state / "import-worker" / "invalid").mkdir()
        with self.assertRaisesRegex(leases.LeaseError, "Multiple import lease records"):
            self.enterContext(leases.open_import_lease(self.state, self.engine))
        next((self.state / "import-worker").glob("[0-9a-f]*")).rmdir()
        with self.assertRaisesRegex(leases.LeaseError, "invalid lease identity"):
            self.enterContext(leases.open_import_lease(self.state, self.engine))
