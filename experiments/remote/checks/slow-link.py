#!/usr/bin/env python3
"""A TCP proxy that makes a link slow, stalled or cut, for trying the client
over SSH as if the host were far away.

    slow-link.py <listen port> <target port> <one-way delay ms>

Each byte arrives `delay` later in each direction, in order. SIGUSR1 stalls
the link (bytes are held, as on a network that stops answering) or resumes
it; SIGUSR2 cuts every connection, as a dropped network would.
"""

import asyncio
import signal
import sys
import time

listen_port, target_port, delay_ms = (int(a) for a in sys.argv[1:4])
DELAY = delay_ms / 1000
stalled = asyncio.Event()  # Set while stalled.
connections = set()


async def pipe(reader, writer):
    queue = asyncio.Queue()

    async def receive():
        while data := await reader.read(65536):
            await queue.put((time.monotonic() + DELAY, data))
        await queue.put(None)

    async def deliver():
        while (item := await queue.get()) is not None:
            due, data = item
            await asyncio.sleep(max(0, due - time.monotonic()))
            while stalled.is_set():
                await asyncio.sleep(0.05)
            writer.write(data)
            await writer.drain()
        writer.close()

    await asyncio.gather(receive(), deliver(), return_exceptions=True)


async def handle(client_reader, client_writer):
    server_reader, server_writer = await asyncio.open_connection("127.0.0.1", target_port)
    pair = (client_writer, server_writer)
    connections.add(pair)
    try:
        await asyncio.gather(
            pipe(client_reader, server_writer),
            pipe(server_reader, client_writer),
            return_exceptions=True,
        )
    finally:
        connections.discard(pair)


def toggle_stall():
    if stalled.is_set():
        stalled.clear()
        print("resumed", flush=True)
    else:
        stalled.set()
        print("stalled", flush=True)


def cut():
    for pair in list(connections):
        for writer in pair:
            writer.transport.abort()
    print(f"cut {len(connections)}", flush=True)


async def main():
    loop = asyncio.get_running_loop()
    loop.add_signal_handler(signal.SIGUSR1, toggle_stall)
    loop.add_signal_handler(signal.SIGUSR2, cut)
    server = await asyncio.start_server(handle, "127.0.0.1", listen_port)
    print(f"127.0.0.1:{listen_port} -> {target_port}, {delay_ms} ms each way", flush=True)
    async with server:
        await server.serve_forever()


asyncio.run(main())
