#!/usr/bin/env python3
"""Synthetic SMTP/DNS peer for the normal Mox server, never an SMTP relay.

The DNS server is installed only in the isolated Mox namespace's resolv.conf.
It answers .test names with loopback addresses and never forwards queries.
All files belong in an ignored private fixture directory, not production data.
"""
import argparse
import base64
import email
import email.policy
import hashlib
import imaplib
import json
import pathlib
import re
import signal
import smtplib
import socketserver
import struct
import subprocess
import threading
import time
import urllib.parse
import urllib.request
from email.message import EmailMessage

ATTACHMENT = b"Personal Hub synthetic attachment\x00\xff\r\n"
ADDRESS = "mox@localhost"
PASSWORD = "moxmoxmox"  # Mox localserve -initonly synthetic account, never real.
LOCK = threading.Lock()


def write_json(path, value):
    temporary = path.with_suffix(".tmp")
    temporary.write_text(json.dumps(value, indent=2), encoding="utf-8")
    temporary.replace(path)


def wire_name(name):
    return b"".join(bytes([len(p)]) + p.encode("ascii") for p in name.split(".")) + b"\0"


class DNS(socketserver.BaseRequestHandler):
    def handle(self):
        packet, sock = self.request
        if len(packet) < 17:
            return
        offset, labels = 12, []
        while offset < len(packet) and packet[offset]:
            size = packet[offset]
            if size > 63 or offset + size + 1 >= len(packet):
                return
            labels.append(packet[offset + 1:offset + size + 1].decode("ascii").lower())
            offset += size + 1
        offset += 1
        if offset + 4 > len(packet):
            return
        name = ".".join(labels)
        kind, _ = struct.unpack("!HH", packet[offset:offset + 4])
        question = packet[12:offset + 4]
        answers, code = [], 0
        # Every synthetic destination is local; unexpected names fail closed.
        if name.endswith(".test"):
            if kind == 1:
                address = b"\x7f\0\0\1" if name.endswith("sender-fixture.test") else b"\x7f\0\0\2"
                answers.append(address)
            elif kind == 15:
                answers.append(struct.pack("!H", 10) + wire_name("mx.mx-fixture.test"))
            elif kind == 16 and name == "sender-fixture.test":
                value = b"v=spf1 ip4:127.0.0.0/8 -all"
                answers.append(bytes([len(value)]) + value)
        elif name == "localhost":
            if kind == 1:
                answers.append(b"\x7f\0\0\1")
            elif kind == 28:
                answers.append(b"\0" * 15 + b"\1")
        elif kind == 12 and name in ("1.0.0.127.in-addr.arpa", "2.0.0.127.in-addr.arpa"):
            answers.append(wire_name("smtp.sender-fixture.test"))
        else:
            code = 3
        body = b"".join(b"\xc0\x0c" + struct.pack("!HHIH", kind, 1, 5, len(v)) + v for v in answers)
        header = packet[:2] + struct.pack("!HHHHH", 0x8400 | (packet[2] & 1) << 8 | code, 1, len(answers), 0, 0)
        sock.sendto(header + question + body, self.client_address)


class SMTP(socketserver.StreamRequestHandler):
    def reply(self, text):
        self.wfile.write(text.encode("ascii") + b"\r\n")
        self.wfile.flush()

    def handle(self):
        self.request.settimeout(30)
        recipients = []
        self.reply("220 mx.mx-fixture.test ESMTP isolated receiver")
        while line := self.rfile.readline(65537):
            verb = line.split(None, 1)[0].upper()
            if verb in (b"EHLO", b"HELO"):
                self.reply("250 mx.mx-fixture.test")
            elif verb == b"MAIL":
                recipients = []
                self.reply("250 2.1.0 sender accepted")
            elif verb == b"RCPT":
                match = re.search(rb"<([^>]+)>", line)
                address = match[1].decode("ascii") if match else "invalid"
                with LOCK:
                    policy = json.loads((self.server.state / "policy.json").read_text())
                    with (self.server.state / "attempts.jsonl").open("a") as out:
                        out.write(json.dumps({"recipient": address, "at": time.time()}) + "\n")
                if address.startswith("permanent@"):
                    self.reply("550 5.1.1 synthetic permanent failure")
                elif address.startswith("defer@") and not policy["release_deferred"]:
                    self.reply("451 4.2.0 synthetic temporary failure")
                else:
                    recipients.append(address)
                    self.reply("250 2.1.5 recipient accepted")
            elif verb == b"DATA" and recipients:
                self.reply("354 End with dot")
                chunks, total = [], 0
                while raw := self.rfile.readline(65537):
                    if raw == b".\r\n":
                        break
                    chunks.append(raw[1:] if raw.startswith(b"..") else raw)
                    total += len(raw)
                    if total > 32 * 1024 * 1024:
                        return
                data = b"".join(chunks)
                with LOCK:
                    policy = json.loads((self.server.state / "policy.json").read_text())
                if any(address.startswith("datafail") for address in recipients) and not policy.get("release_data_failure", False):
                    self.reply("451 4.3.0 synthetic DATA failure")
                    continue
                digest = hashlib.sha256(data).hexdigest()
                with LOCK:
                    (self.server.state / (digest + ".eml")).write_bytes(data)
                    with (self.server.state / "delivered.jsonl").open("a") as out:
                        out.write(json.dumps({"recipients": recipients, "sha256": digest}) + "\n")
                self.reply("250 2.0.0 synthetic message durably saved")
            elif verb == b"QUIT":
                self.reply("221 Bye")
                return
            elif verb in (b"RSET", b"NOOP"):
                recipients = []
                self.reply("250 OK")
            else:
                self.reply("502 Command unavailable")


class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True


def serve(state):
    state.mkdir(parents=True, exist_ok=True)
    if not (state / "policy.json").exists():
        write_json(state / "policy.json", {"release_deferred": False})
    with socketserver.ThreadingUDPServer(("127.0.0.1", 53), DNS) as dns, Server(("127.0.0.2", 25), SMTP) as smtp:
        smtp.state = state
        threading.Thread(target=dns.serve_forever, daemon=True).start()
        threading.Thread(target=smtp.serve_forever, daemon=True).start()
        print("READY: isolated DNS 127.0.0.1:53; SMTP 127.0.0.2:25", flush=True)
        signal.pause()


def control(runtime, *args, allow_fail=False):
    result = subprocess.run([str(runtime / "mox"), "-config", str(runtime / "mox.conf"), *args],
                            capture_output=True, timeout=20)
    if not allow_fail and result.returncode:
        raise AssertionError("Mox control failed: " + " ".join(args))
    return result


def wait_for(fn, label, seconds=50):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        value = fn()
        if value:
            print("PASS: " + label, flush=True)
            return value
        time.sleep(0.25)
    raise AssertionError("Timed out: " + label)


def retired(runtime, ident):
    result = control(runtime, "queue", "retired", "print", str(ident), allow_fail=True)
    return json.loads(result.stdout) if result.returncode == 0 else None


def imap_messages(mailbox="Inbox"):
    with imaplib.IMAP4("127.0.0.1", 1143) as client:
        client.login(ADDRESS, PASSWORD)
        client.select(mailbox, readonly=True)
        _, data = client.uid("search", None, "ALL")
        result = []
        for ident in data[0].split():
            _, parts = client.uid("fetch", ident, "(BODY.PEEK[])")
            for part in parts:
                if isinstance(part, tuple):
                    result.append(email.message_from_bytes(part[1], policy=email.policy.default))
        return result


def submit(request):
    req = urllib.request.Request("http://127.0.0.1:1080/webapi/v0/Send",
        data=urllib.parse.urlencode({"request": json.dumps(request)}).encode(),
        headers={"Content-Type": "application/x-www-form-urlencoded", "Authorization": "Basic " + base64.b64encode((ADDRESS + ":" + PASSWORD).encode()).decode()})
    with urllib.request.urlopen(req, timeout=20) as response:
        return json.load(response)


def check(runtime, state):
    assert runtime.is_dir() and runtime.name.startswith("personal-hub-hosted.")
    # An unauthenticated SMTP connection must not be permitted to relay.
    with smtplib.SMTP("127.0.0.1", 1025, timeout=20) as peer:
        peer.ehlo("smtp.sender-fixture.test")
        peer.mail("sender@sender-fixture.test")
        code, _ = peer.rcpt("unauthorized@mx-fixture.test")
        assert 500 <= code < 600, code
    print("PASS: unauthenticated relay rejected", flush=True)
    marker = "hub-fixture-" + str(time.time_ns())
    incoming = EmailMessage()
    incoming["From"] = "sender@sender-fixture.test"
    incoming["To"] = ADDRESS
    incoming["Subject"] = marker
    incoming["Message-ID"] = "<" + marker + "@sender-fixture.test>"
    incoming["Date"] = email.utils.formatdate(localtime=False)
    incoming.set_content("Real SMTP inbound synthetic message.")
    incoming.add_attachment(ATTACHMENT, maintype="application", subtype="octet-stream", filename="fixture.bin")
    with smtplib.SMTP("127.0.0.1", 1025, timeout=30) as peer:
        peer.ehlo("smtp.sender-fixture.test")
        refused = peer.send_message(incoming)
        assert not refused
    message = wait_for(lambda: next((m for m in imap_messages() if m["Subject"] == marker), None), "SMTP inbound persisted and readable through IMAP")
    assert next(message.iter_attachments()).get_payload(decode=True) == ATTACHMENT
    print("PASS: inbound attachment exact bytes", flush=True)
    request = {"From": [{"Address": ADDRESS}], "To": [{"Address": "ok@mx-fixture.test"}],
               "CC": [{"Address": "defer@mx-fixture.test"}], "BCC": [{"Address": "permanent@mx-fixture.test"}],
               "Subject": marker + " outbound", "MessageID": "<" + marker + "@localhost>", "Text": "Direct MX delivery fixture.", "SaveSent": True,
               "AttachedFiles": [{"Name": "fixture.bin", "ContentType": "application/octet-stream", "Data": base64.b64encode(ATTACHMENT).decode()}]}
    submission = submit(request)
    entries = submission["Submissions"]
    assert len(entries) == 3, submission
    ids = [entry["QueueMsgID"] for entry in entries]
    write_json(state / "checkpoint.json", {"marker": marker, "queue_ids": ids, "submissions": entries})
    def status_ready():
        statuses = [retired(runtime, ident) for ident in ids]
        return statuses if sum(s is not None for s in statuses) == 2 else None
    statuses = wait_for(status_ready, "direct SMTP success and permanent failure retired; temporary failure remains queued")
    assert sorted(s["Success"] for s in statuses if s) == [False, True]
    deferred = ids[next(i for i, status in enumerate(statuses) if status is None)]
    live = control(runtime, "queue", "list", "-ids", str(deferred)).stdout.decode()
    assert "451" in live and "synthetic temporary failure" in live
    wait_for(lambda: any(m.get_content_type() == "multipart/report" and marker in m.as_string() for m in imap_messages()), "permanent SMTP failure generated a matching DSN mailbox message")
    delivered = [json.loads(line) for line in (state / "delivered.jsonl").read_text().splitlines()]
    sent = next(row for row in reversed(delivered) if "ok@mx-fixture.test" in row["recipients"])
    mime = email.message_from_bytes((state / (sent["sha256"] + ".eml")).read_bytes(), policy=email.policy.default)
    assert not mime["Bcc"]
    assert next(mime.iter_attachments()).get_payload(decode=True) == ATTACHMENT
    print("PASS: outbound actual MIME/attachment and Bcc privacy", flush=True)
    data_failure = submit({"From": [{"Address": ADDRESS}], "To": [{"Address": "datafail1@mx-fixture.test"}, {"Address": "datafail2@mx-fixture.test"}], "Subject": marker + " DATA", "Text": "SMTP DATA failure after both RCPTs accept.", "SaveSent": True})
    data_ids = [item["QueueMsgID"] for item in data_failure["Submissions"]]
    assert len(data_ids) == 2
    wait_for(lambda: all("451" in control(runtime, "queue", "list", "-ids", str(ident)).stdout.decode() for ident in data_ids), "DATA 451 preserves both accepted RCPT recipients in queue")
    assert all(retired(runtime, ident) is None for ident in data_ids)
    write_json(state / "checkpoint.json", {"marker": marker, "queue_ids": ids, "deferred": deferred, "data_failure": data_ids})
    print("CHECKPOINT: restart normal Mox, then run resume with the same runtime/state", flush=True)


def resume(runtime, state):
    checkpoint = json.loads((state / "checkpoint.json").read_text())
    ident = checkpoint["deferred"]
    assert any(m["Subject"] == checkpoint["marker"] for m in imap_messages())
    assert str(ident) in control(runtime, "queue", "list", "-ids", str(ident)).stdout.decode()
    print("PASS: mailbox and deferred queue survived process restart", flush=True)
    write_json(state / "policy.json", {"release_deferred": True, "release_data_failure": True})
    # Expedite the existing SMTP queue item, never submit a second message.
    control(runtime, "queue", "schedule", "-ids", str(ident), "-now", "0")
    result = wait_for(lambda: retired(runtime, ident), "same queued submission retried after restart")
    assert result["Success"] is True
    delivered = [json.loads(line) for line in (state / "delivered.jsonl").read_text().splitlines()]
    assert any("defer@mx-fixture.test" in row["recipients"] for row in delivered)
    print("PASS: direct SMTP temporary retry completed; no Hub resubmission", flush=True)
    for ident in checkpoint["data_failure"]:
        control(runtime, "queue", "schedule", "-ids", str(ident), "-now", "0")
        result = wait_for(lambda: retired(runtime, ident), "DATA-failed queue item retried after restart")
        assert result["Success"] is True


def reasons(runtime, state):
    for message in imap_messages("Rejects")[-3:]:
        print(message["X-Mox-Reason"], flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["serve", "check", "resume", "reasons"])
    parser.add_argument("--state", required=True, type=pathlib.Path)
    parser.add_argument("--runtime", type=pathlib.Path)
    args = parser.parse_args()
    if args.mode == "serve":
        serve(args.state.resolve())
    else:
        if args.runtime is None:
            parser.error("--runtime is required for check/resume")
        globals()[args.mode](args.runtime.resolve(), args.state.resolve())
