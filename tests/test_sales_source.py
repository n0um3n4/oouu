"""Test selection without opening a distractor or accepting a linked source."""

import os
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from tools.sales_csv import MAX_SOURCE_BYTES
from tools.sales_source import SOURCE_NAME, read_sales_fixture
from tools.spec_harness import SpecError


class SalesSourceTests(unittest.TestCase):
    def setUp(self) -> None:
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.source = self.root / SOURCE_NAME

    def test_only_the_exact_basename_is_selected(self) -> None:
        (self.root / "sales-previous.fixture.csv").write_bytes(b"previous report")
        with self.assertRaisesRegex(SpecError, "could not open the reviewed"):
            read_sales_fixture(self.root)

        self.source.write_bytes(b"reviewed report")
        (self.root / ".sales.fixture.csv").write_bytes(b"hidden")
        self.assertEqual(read_sales_fixture(self.root), b"reviewed report")

    def test_linked_source_and_linked_directory_are_rejected(self) -> None:
        other = self.root / "previous.csv"
        other.write_bytes(b"synthetic")
        self.source.symlink_to(other.name)
        with self.assertRaisesRegex(SpecError, "could not open the reviewed"):
            read_sales_fixture(self.root)

        self.source.unlink()
        os.link(other, self.source)
        with self.assertRaisesRegex(SpecError, "standalone regular file"):
            read_sales_fixture(self.root)

        alias = self.root / "alias"
        alias.symlink_to(self.root, target_is_directory=True)
        with self.assertRaisesRegex(SpecError, "could not open the reviewed"):
            read_sales_fixture(alias)

    def test_fifo_is_rejected_without_waiting_for_a_writer(self) -> None:
        os.mkfifo(self.source)
        with self.assertRaisesRegex(SpecError, "standalone regular file"):
            read_sales_fixture(self.root)

    def test_byte_limit_checks_the_file_and_the_actual_read(self) -> None:
        self.source.write_bytes(b"x" * MAX_SOURCE_BYTES)
        self.assertEqual(len(read_sales_fixture(self.root)), MAX_SOURCE_BYTES)
        self.source.write_bytes(b"x" * (MAX_SOURCE_BYTES + 1))
        with self.assertRaisesRegex(SpecError, "1 MiB"):
            read_sales_fixture(self.root)

        # Simulate an old size from the initial stat when the file grew.
        stale_info = self.source.stat()
        stale_info = os.stat_result((*stale_info[:6], MAX_SOURCE_BYTES, *stale_info[7:]))
        with patch("tools.sales_source.os.fstat", return_value=stale_info):
            with self.assertRaisesRegex(SpecError, "1 MiB"):
                read_sales_fixture(self.root)

    def test_unsupported_descriptor_access_fails_before_open(self) -> None:
        with patch("tools.sales_source.os.supports_dir_fd", set()):
            with self.assertRaisesRegex(SpecError, "descriptor-relative"):
                read_sales_fixture(self.root)
