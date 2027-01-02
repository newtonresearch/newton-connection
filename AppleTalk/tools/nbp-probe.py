#!/usr/bin/env python3
"""Find out which AppleTalk replies a Newton accepts. Run with sudo.

Waits for a Newton searching for a dock, sends it AppleTalk echo requests, and
answers its search with several variants, each under its own name. The names
that show up on the Newton are the variants that work.

usage: sudo python3 nbp-probe.py INTERFACE [SECONDS]
"""
import fcntl, os, re, select, struct, subprocess, sys, time

MCAST = bytes.fromhex("090007ffffff")
DDP, AARP = bytes.fromhex("aaaa03080007809b"), bytes.fromhex("aaaa0300000080f3")
NET, NODE = 65500, 77
ECHO_SOCK = 200

# name, entry number, checksum filled in, sent to everyone instead of the Newton only
VARIANTS = [
    ("A plain", 0, True, False),
    ("B entry1", 1, True, False),
    ("C nosum", 0, False, False),
    ("D entry1 nosum", 1, False, False),
    ("E everyone", 0, True, True),
    ("F everyone entry1 nosum", 1, False, True),
]


def checksum(data):
    c = 0
    for b in data:
        c = (c + b) & 0xFFFF
        c = ((c << 1) | (c >> 15)) & 0xFFFF
    return c or 0xFFFF


def frame(dst, src, snap, payload):
    body = snap + payload
    return (dst + src + struct.pack(">H", len(body)) + body).ljust(60, b"\0")


def ddp(dst, dsock, ssock, kind, data, summed):
    tail = struct.pack(">HHBBBBB", dst[0], NET, dst[1], NODE, dsock, ssock, kind) + data
    return struct.pack(">HH", len(tail) + 4, checksum(tail) if summed else 0) + tail


def pstr(s):
    return bytes([len(s)]) + s


def reply(dst, dsock, tid, i):
    name, entry, summed, _ = VARIANTS[i]
    data = bytes([0x31, tid]) + struct.pack(">HBBB", NET, NODE, 130 + i, entry)
    return ddp(dst, dsock, 2, 2, data + pstr(name.encode()) + pstr(b"Docker") + pstr(b"*"), summed)


def aarp(op, mac, tmac, tnet, tnode):
    return (struct.pack(">HHBBH", 1, 0x809B, 6, 4, op) + mac + struct.pack(">BHB", 0, NET, NODE)
            + tmac + struct.pack(">BHB", 0, tnet, tnode))


def open_bpf(iface):
    for n in range(256):
        try:
            fd = os.open(f"/dev/bpf{n}", os.O_RDWR)
            break
        except PermissionError:
            sys.exit("can't open /dev/bpf: run this with sudo")
        except OSError:
            continue
    else:
        sys.exit("no free /dev/bpf device")
    fcntl.ioctl(fd, 0x8020426C, struct.pack("16s16x", iface.encode()))  # BIOCSETIF
    for request in (0x80044270, 0x80044275):  # BIOCIMMEDIATE, BIOCSHDRCMPLT
        fcntl.ioctl(fd, request, struct.pack("I", 1))
    fcntl.ioctl(fd, 0x80044277, struct.pack("I", 0))  # BIOCSSEESENT: not our own
    fcntl.ioctl(fd, 0x20004269)  # BIOCPROMISC
    size = struct.unpack("I", fcntl.ioctl(fd, 0x40044266, b"\0" * 4))[0]
    return fd, size


def packets(buf):
    at = 0
    while at + 18 <= len(buf):
        caplen, _, hdrlen = struct.unpack_from("IIH", buf, at + 8)
        yield buf[at + hdrlen:at + hdrlen + caplen]
        at += (hdrlen + caplen + 3) & ~3


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    iface, seconds = sys.argv[1], float(sys.argv[2]) if len(sys.argv) > 2 else 60
    info = subprocess.run(["ifconfig", iface], capture_output=True, text=True).stdout
    found = re.search(r"ether ([0-9a-f:]{17})", info)
    if not found:
        sys.exit(f"no Ethernet interface {iface}")
    mac = bytes.fromhex(found[1].replace(":", ""))
    fd, size = open_bpf(iface)
    print(f"On {iface}. Now tap Connect on the Newton; listening for {seconds:.0f} seconds.", flush=True)
    newton, lookups, unicast, echoes = None, 0, 0, {"summed": 0, "nosum": 0}
    sent_echo, last_echo, end = 0, 0, time.time() + seconds
    while time.time() < end:
        if newton and sent_echo < 5 and time.time() - last_echo > 1:
            for summed in (True, False):
                data = b"\x01" + (b"summed" if summed else b"nosum")
                os.write(fd, frame(newton[0], mac, DDP, ddp(newton[1], 4, ECHO_SOCK, 4, data, summed)))
            sent_echo, last_echo = sent_echo + 1, time.time()
        if not select.select([fd], [], [], 0.2)[0]:
            continue
        for p in packets(os.read(fd, size)):
            src, snap, body = p[6:12], p[14:22], p[22:]
            if src == mac:
                continue
            if snap == AARP and len(body) >= 28:
                op, tnet, tnode = struct.unpack(">H", body[6:8])[0], *struct.unpack(">HB", body[25:28])
                if (tnet, tnode) == (NET, NODE) and op in (1, 3):
                    print(f"{src.hex(':')} asked for our hardware address; answered", flush=True)
                    os.write(fd, frame(src, mac, AARP, aarp(2, mac, src, *struct.unpack(">HB", body[15:18]))))
            if snap != DDP or len(body) < 13:
                continue
            length = struct.unpack(">H", body[:2])[0] & 0x3FF
            dnet, snet, dnode, snode, dsock, ssock, kind = struct.unpack(">HHBBBBB", body[4:13])
            data = body[13:length]
            if (dnet, dnode) == (NET, NODE):
                unicast += 1
            if kind == 4 and (dnet, dnode) == (NET, NODE) and data[:1] == b"\x02":
                which = data[1:].decode("ascii", "replace")
                echoes[which] = echoes.get(which, 0) + 1
                print(f"echo answered ({which})", flush=True)
            elif kind == 2 and data[:1] == b"\x21" and b"Docker" in data:
                if not newton:
                    print(f"Newton {snet}.{snode} at {src.hex(':')}; its own checksum is "
                          f"{'filled in' if body[2:4] != bytes(2) else 'empty'}", flush=True)
                newton, lookups = (src, (snet, snode)), lookups + 1
                who = struct.unpack(">HBB", data[2:6])
                for i, v in enumerate(VARIANTS):
                    os.write(fd, frame(MCAST if v[3] else src, mac, DDP,
                                       reply(who[:2], who[2], data[1], i)))
    print(f"\nsearches seen: {lookups}; echo requests sent: {sent_echo} of each kind")
    print(f"echo answers: {echoes['summed']} with checksum, {echoes['nosum']} without")
    print(f"packets the Newton or others sent straight to us: {unicast}")
    print("Which names did the Newton list? " + ", ".join(v[0] for v in VARIANTS))


if __name__ == "__main__":
    main()
