"""Forward the published loopback port to the packaged app's private socket."""

import asyncio
from contextlib import suppress

PARALLEL_CONNECTIONS = 16
SOCKET = "/web/browser.sock"


async def copy(source: asyncio.StreamReader, destination: asyncio.StreamWriter) -> None:
    while data := await source.read(64 * 1024):
        destination.write(data)
        await destination.drain()
    destination.write_eof()


async def forward(reader: asyncio.StreamReader, writer: asyncio.StreamWriter,
                  slots: asyncio.Semaphore) -> None:
    try:
        if slots.locked():
            return
        async with slots, asyncio.timeout(8):
            peer_reader, peer_writer = await asyncio.open_unix_connection(SOCKET)
            try:
                async with asyncio.TaskGroup() as exchange:
                    exchange.create_task(copy(reader, peer_writer))
                    exchange.create_task(copy(peer_reader, writer))
            except* OSError:
                pass
            finally:
                peer_writer.close()
    except (OSError, TimeoutError):
        pass
    finally:
        writer.close()
        with suppress(OSError):
            await writer.wait_closed()


async def main() -> None:
    slots = asyncio.Semaphore(PARALLEL_CONNECTIONS)
    server = await asyncio.start_server(lambda reader, writer: forward(reader, writer, slots),
                                        "0.0.0.0", 8787, limit=64 * 1024)
    async with server:
        await server.serve_forever()


if __name__ == "__main__":
    asyncio.run(main())
