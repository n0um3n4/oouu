"""Run a paired browser and the reviewed synthetic sales capture."""

import json
from pathlib import Path
import socket
import subprocess
from tempfile import TemporaryDirectory

from scripts.demo import build_summary

ROOT = Path(__file__).resolve().parents[1]


def main() -> None:
    fixture = (ROOT / "examples/sales-previous.fixture.csv").read_bytes()
    request = b"sales.csv.v1\n" + fixture
    result = b"ok\n" + json.dumps(build_summary(fixture)).encode("utf-8")
    with TemporaryDirectory(prefix="oouu-readme-") as directory, \
            socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as listener:
        endpoint = Path(directory) / "fixture.sock"
        listener.bind(str(endpoint))
        endpoint.chmod(0o600)
        listener.listen(1)
        listener.settimeout(0.2)
        app = subprocess.Popen([
            ROOT / "target/debug/oouu-api", "0", directory, ROOT / "apps/ui/dist",
            "--run-demos", "--import-socket", endpoint, "--watch-launcher", "--retain-imports",
        ], cwd=ROOT, stdin=subprocess.PIPE)
        try:
            while app.poll() is None:
                try:
                    connection, _ = listener.accept()
                except TimeoutError:
                    continue
                with connection, connection.makefile("rb") as message:
                    connection.settimeout(5)
                    snapshot = message.read(len(request) + 1)
                    connection.sendall(result if snapshot == request else b"rejected\n")
        except KeyboardInterrupt:
            pass
        finally:
            if app.stdin is not None:
                app.stdin.close()
            try:
                app.wait(timeout=10)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait()


if __name__ == "__main__":
    main()
