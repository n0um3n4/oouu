import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from scripts.serve_watched_folder import candidates, directory, identity, reply, snapshot
import os


class WatchedFolderTest(unittest.TestCase):
    def test_reads_regular_matching_files_through_the_granted_directory(self):
        with TemporaryDirectory() as root:
            path = Path(root)
            content = b"order_id,currency,amount\n1,MXN,1.25\n"
            (path / "sales.csv").write_bytes(content)
            (path / "other.csv").write_bytes(content)
            (path / "sales-linked.csv").symlink_to(path / "other.csv")
            (path / "folder").mkdir()
            (path / "folder" / "sales.csv").write_bytes(content)
            (path / ".sales-old.csv").write_bytes(content)
            with directory(path) as folder:
                digest = hashlib.sha256(content).hexdigest()
                self.assertEqual(candidates(folder, "sales", ".csv"), [{"name": "sales.csv", "digest": digest}])
                self.assertIsNone(snapshot(folder, "folder/sales.csv"))
                self.assertIsNone(snapshot(folder, "sales-linked.csv"))
                grant = identity(os.fstat(folder))
                request = {"action":"read", "identity":grant, "prefix":"sales", "suffix":".csv",
                           "name":"sales.csv", "digest": digest}
                self.assertEqual(reply(request, folder), b"ok\n" + content)
                with self.assertRaises(ValueError):
                    reply({**request, "identity": "elsewhere"}, folder)
                (path / "sales.csv").write_bytes(content + b"2,MXN,1.00\n")
                with self.assertRaises(ValueError):
                    reply(request, folder)
                self.assertEqual(json.loads(reply({"action":"identity"}, folder))["identity"], grant)

    def test_rejects_hard_links_before_reading(self):
        with TemporaryDirectory() as root:
            path = Path(root)
            (path / "original.csv").write_bytes(b"synthetic")
            (path / "sales.csv").hardlink_to(path / "original.csv")
            with directory(path) as folder:
                self.assertIsNone(snapshot(folder, "sales.csv"))
