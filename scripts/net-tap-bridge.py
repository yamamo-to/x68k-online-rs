#!/usr/bin/env python3
"""Zero-dependency WebSocket <-> Linux TAP raw Ethernet bridge for x68k-rs Neptune-X (ne0).

Usage:
  python3 net-tap-bridge.py --tap tap-x68k --host 127.0.0.1 --port 8069

Requires a pre-created TAP interface (e.g. `ip tuntap add dev tap-x68k mode tap user <user>`)
bridged to the host LAN NIC (`br0`).
"""

import argparse
import asyncio
import base64
import fcntl
import hashlib
import os
import struct
import sys

TUNSETIFF = 0x400454CA
IFF_TAP = 0x0002
IFF_NO_PI = 0x1000
WS_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"


def open_tap(name: str) -> int:
    fd = os.open("/dev/net/tun", os.O_RDWR | os.O_NONBLOCK)
    ifr = struct.pack("16sH", name.encode("ascii"), IFF_TAP | IFF_NO_PI)
    fcntl.ioctl(fd, TUNSETIFF, ifr)
    return fd


def ws_encode_frame(opcode: int, payload: bytes) -> bytes:
    n = len(payload)
    if n < 126:
        hdr = bytes([0x80 | opcode, n])
    elif n < 65536:
        hdr = struct.pack("!BBH", 0x80 | opcode, 126, n)
    else:
        hdr = struct.pack("!BBQ", 0x80 | opcode, 127, n)
    return hdr + payload


async def ws_read_frame(reader: asyncio.StreamReader):
    b = await reader.readexactly(2)
    opcode = b[0] & 0x0F
    masked = (b[1] & 0x80) != 0
    length = b[1] & 0x7F
    if length == 126:
        length = struct.unpack("!H", await reader.readexactly(2))[0]
    elif length == 127:
        length = struct.unpack("!Q", await reader.readexactly(8))[0]
    if length > 65536:
        raise ValueError("frame too large")
    mask = await reader.readexactly(4) if masked else None
    data = bytearray(await reader.readexactly(length))
    if mask is not None:
        for i in range(length):
            data[i] ^= mask[i & 3]
    return opcode, bytes(data)


async def ws_handshake(reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> bool:
    req = await reader.readuntil(b"\r\n\r\n")
    key = None
    for line in req.decode("latin1").split("\r\n")[1:]:
        if ":" in line:
            k, v = line.split(":", 1)
            if k.strip().lower() == "sec-websocket-key":
                key = v.strip()
                break
    if not key:
        writer.write(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n")
        await writer.drain()
        return False
    accept = base64.b64encode(hashlib.sha1((key + WS_GUID).encode("ascii")).digest()).decode("ascii")
    resp = (
        "HTTP/1.1 101 Switching Protocols\r\n"
        "Upgrade: websocket\r\n"
        "Connection: Upgrade\r\n"
        f"Sec-WebSocket-Accept: {accept}\r\n\r\n"
    ).encode("ascii")
    writer.write(resp)
    await writer.drain()
    return True


async def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--tap", default="tap-x68k")
    ap.add_argument("--host", default="127.0.0.1")
    ap.add_argument("--port", type=int, default=8069)
    args = ap.parse_args()

    tap_fd = open_tap(args.tap)
    clients: set[asyncio.StreamWriter] = set()
    loop = asyncio.get_running_loop()

    def on_tap_readable():
        while True:
            try:
                frame = os.read(tap_fd, 2048)
            except BlockingIOError:
                break
            except OSError:
                break
            if not frame or len(frame) < 14 or not clients:
                continue
            pkt = ws_encode_frame(0x2, frame)
            dead = []
            for w in clients:
                try:
                    w.write(pkt)
                except Exception:
                    dead.append(w)
            for w in dead:
                clients.discard(w)

    loop.add_reader(tap_fd, on_tap_readable)

    async def handle_client(reader: asyncio.StreamReader, writer: asyncio.StreamWriter):
        peer = writer.get_extra_info("peername")
        try:
            if not await ws_handshake(reader, writer):
                return
            clients.add(writer)
            print(f"[tap-bridge] client connected: {peer} (total={len(clients)})", flush=True)
            while True:
                opcode, payload = await ws_read_frame(reader)
                if opcode == 0x8:  # Close
                    writer.write(ws_encode_frame(0x8, b""))
                    await writer.drain()
                    break
                elif opcode == 0x9:  # Ping
                    writer.write(ws_encode_frame(0xA, payload))
                    await writer.drain()
                elif opcode == 0x2 and 14 <= len(payload) <= 1536:  # Binary Ethernet frame
                    try:
                        os.write(tap_fd, payload)
                    except BlockingIOError:
                        pass
        except (asyncio.IncompleteReadError, ConnectionError, ValueError):
            pass
        finally:
            clients.discard(writer)
            try:
                writer.close()
                await writer.wait_closed()
            except Exception:
                pass
            print(f"[tap-bridge] client disconnected: {peer} (total={len(clients)})", flush=True)

    server = await asyncio.start_server(handle_client, args.host, args.port)
    print(f"[tap-bridge] listening on ws://{args.host}:{args.port} <-> TAP {args.tap}", flush=True)
    async with server:
        await server.serve_forever()


if __name__ == "__main__":
    try:
        asyncio.run(main())
    except KeyboardInterrupt:
        sys.exit(0)
