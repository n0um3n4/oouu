"""Select the reviewed sales fixture and read it through a pinned directory."""

import os
from pathlib import Path
import stat

from tools.sales_csv import MAX_SOURCE_BYTES
from tools.spec_harness import SpecError


SOURCE_NAME = "sales.fixture.csv"


def read_sales_fixture(directory: Path) -> bytes:
    """Read only the fixed fixture name from the supplied demo directory."""
    if os.open not in os.supports_dir_fd:
        raise SpecError("sales fixture selection requires descriptor-relative file access")

    try:
        folder = os.open(directory, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
        try:
            descriptor = os.open(
                SOURCE_NAME, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=folder,
            )
            with os.fdopen(descriptor, "rb") as source:
                info = os.fstat(source.fileno())
                if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
                    raise SpecError("sales fixture must be a standalone regular file")
                if info.st_size > MAX_SOURCE_BYTES:
                    raise SpecError("sales CSV exceeds the 1 MiB fixture limit")
                data = source.read(MAX_SOURCE_BYTES + 1)
                if len(data) > MAX_SOURCE_BYTES:
                    raise SpecError("sales CSV exceeds the 1 MiB fixture limit")
                return data
        finally:
            os.close(folder)
    except OSError as error:
        raise SpecError(f"could not open the reviewed sales fixture: {SOURCE_NAME}") from error
