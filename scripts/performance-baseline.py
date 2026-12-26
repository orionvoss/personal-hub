#!/usr/bin/env python3
"""Reproducible synthetic release baseline. Never opens the default/user database."""
import argparse
import concurrent.futures
import datetime as dt
import http.client
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import shlex
import signal
import sqlite3
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parent.parent
PROFILES = {"daily": (64, 8, 240, 32), "large": (1000, 100, 3000, 500),
            "near": (1000, 950, 12000, 1000)}
DAY = dt.date(2026, 10, 1)


def encode(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def event(day, title="synthetic"):
    return {"title": title, "description": None, "location": None,
            "time": {"type": "all_day", "start_date": day.isoformat(),
                     "end_date": (day + dt.timedelta(days=1)).isoformat()}}


def seed(db, profile):
    """Typed canonical requests/receipts plus full transitions, verified by backup."""
    events, series, todos, projects = PROFILES[profile]
    c = sqlite3.connect(db)
    c.execute("PRAGMA foreign_keys=ON")

    def receipt(table, key, mutation, kind, snapshot, columns):
        names = ["entity_type", "version", "deleted", "receipt_namespace"] + list(columns)
        values = [kind, snapshot["version"], snapshot["deleted"], "perf"] + list(columns.values())
        sequence = c.execute("INSERT INTO object_changes(" + ",".join(names) + ") VALUES(" +
                             ",".join("?" for _ in names) + ")", values).lastrowid
        params = ("perf", key, encode(mutation), 200, encode({kind: snapshot, "sequence": sequence}))
        if kind in ("todo", "project"):
            params += (sequence - 1,)
        placeholders = ",".join("?" for _ in params)
        c.execute(f"INSERT INTO {table} VALUES({placeholders})", params)

    for i in range(projects):
        id_ = f"r-{i:06}"
        data = {"kind": "project", "title": "synthetic", "description": None,
                "start_date": None, "end_date": None, "parent_id": None}
        snapshot = {"id": id_, "version": 1, "deleted": False, "data": data}
        c.execute("INSERT INTO time_projects VALUES(?,1,0,?)", (id_, encode(data)))
        mutation = {"request_id": id_, "project_id": id_, "base_version": 0,
                    "operation": {"type": "create", "data": data}}
        receipt("project_requests", id_, mutation, "project", snapshot,
                {"project_id": id_, "project_data": encode(data)})
    for i in range(events):
        id_ = f"e-{i:06}"
        data = event(DAY + dt.timedelta(days=i % 31))
        if i % 2:
            day = (DAY + dt.timedelta(days=i % 31)).isoformat()
            data["time"] = {"type": "timed", "start_at": day + "T09:00:00.000000000Z",
                            "end_at": day + "T10:00:00.000000000Z", "time_zone": "UTC"}
        c.execute("INSERT INTO events VALUES(?,1,0,?)", (id_, encode(data)))
        mutation = {"request_id": id_, "event_id": id_, "base_version": 0,
                    "operation": {"type": "create", "data": data}}
        receipt("event_requests", id_, mutation, "event",
                {"id": id_, "version": 1, "deleted": False, "data": data},
                {"event_id": id_, "event_data": encode(data)})
    for i in range(series):
        id_ = f"s-{i:06}"
        data = event(DAY + dt.timedelta(days=i % 28))
        rule = {"frequency": "monthly", "interval": 1, "weekdays": [],
                "ending": {"type": "count", "count": 12}}
        aggregate = {"event": data, "rule": rule, "exceptions": []}
        for version in range(1, 4):
            key = f"{id_}-{version}"
            if version == 1:
                operation = {"type": "create", "event": data, "rule": rule}
            elif version == 2:
                operation = {"type": "cancel_instance", "position": 1}
                aggregate["exceptions"].append({"position": 1, "cancelled": True, "data": None})
            else:
                moved = event(dt.date(2026, 12, 15))
                operation = {"type": "replace_instance", "position": 2, "data": moved}
                aggregate["exceptions"].append({"position": 2, "cancelled": False, "data": moved})
            c.execute("INSERT INTO calendar_series VALUES(?,?,0,?) ON CONFLICT(id) DO UPDATE SET version=excluded.version,data=excluded.data",
                      (id_, version, encode(aggregate)))
            mutation = {"request_id": key, "series_id": id_, "base_version": version - 1, "operation": operation}
            receipt("series_requests", key, mutation, "series",
                    {"id": id_, "version": version, "deleted": False, "data": aggregate},
                    {"series_id": id_, "series_data": encode(aggregate)})
    for i in range(todos):
        id_ = f"t-{i:06}"
        day = DAY + dt.timedelta(days=i % 31 + (31 if i % 3 == 0 else 0))
        due_day = day - dt.timedelta(days=1) if i % 8 == 3 else day
        deadline = None if i % 4 < 2 else (
            {"type": "date", "date": due_day.isoformat()} if i % 2 == 0 else
            {"type": "instant", "at": due_day.isoformat() + "T12:00:00.123456789Z", "time_zone": "UTC"})
        plan = None if i % 4 in (0, 2) else {
            "start_at": day.isoformat() + "T09:00:00.123456789Z",
            "end_at": day.isoformat() + "T10:00:00.987654321Z", "time_zone": "UTC"}
        for version in (1, 2):
            key = f"{id_}-{version}"
            deleted = version == 2 and i % 20 == 0
            completed = version == 2 and i % 5 == 0
            current = None if deleted or (version == 2 and i % 16 == 2) else deadline
            planned = None if deleted or (version == 2 and i % 16 == 3) else plan
            title = None if deleted else "synthetic"
            done = None if deleted else completed
            if version == 1:
                operation = {"type": "create", "title": title, "deadline": deadline, "plan": plan}
            elif deleted:
                operation = {"type": "delete"}
            else:
                operation = {"type": "update", "title": title, "deadline": current,
                             "completed": completed, "plan": planned}
            snapshot = {"id": id_, "version": version, "deleted": deleted, "title": title, "completed": done}
            if current is not None:
                snapshot["deadline"] = current
            if planned is not None:
                snapshot["plan"] = planned
            c.execute("INSERT INTO todos(id,version,deleted,title,completed,deadline,plan) VALUES(?,?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET version=excluded.version,deleted=excluded.deleted,title=excluded.title,completed=excluded.completed,deadline=excluded.deadline,plan=excluded.plan",
                      (id_, version, deleted, title, done, None if current is None else encode(current),
                       None if planned is None else encode(planned)))
            mutation = {"request_id": key, "todo_id": id_, "base_version": version - 1, "operation": operation}
            receipt("todo_requests", key, mutation, "todo", snapshot,
                    {"todo_id": id_, "title": title, "completed": done,
                     "deadline": None if current is None else encode(current),
                     "plan": None if planned is None else encode(planned)})
    seed_finance(c, profile)
    c.commit()
    c.close()




def seed_finance(c, profile):
    """Runtime-only exact integer authority, projections and canonical receipts."""
    n = {"daily": 400, "large": 8000, "near": 18000}[profile]
    stamp = dt.datetime.now(dt.UTC).strftime("%Y-%m-%dT%H:%M:%S.000000000Z")
    balances = {"perf-cny": 0, "perf-usd": 0}

    def decimal(units):
        sign = "-" if units < 0 else ""
        whole, fraction = divmod(abs(units), 100_000_000)
        tail = f"{fraction:08}".rstrip("0")
        return sign + str(whole) + ("." + tail if tail else "")

    def storage(value):
        if isinstance(value, list):
            return [storage(x) for x in value]
        if isinstance(value, dict):
            result = {}
            for key, val in value.items():
                if key in ("initial", "amount", "limit"):
                    sign = -1 if val.startswith("-") else 1
                    parts = val.lstrip("-").split(".")
                    result[key] = sign * (int(parts[0]) * 100_000_000 + int((parts[1] if len(parts) > 1 else "").ljust(8, "0")))
                else:
                    result[key] = storage(val)
            return result
        return value

    def insert(id_, data, operation, record_receipt=True):
        kind = data["type"]
        snapshot = {"id": id_, "kind": kind, "version": 1, "deleted": False,
                    "created_at": stamp, "updated_at": stamp, "data": data}
        encoded = json.dumps(storage(data), ensure_ascii=False, sort_keys=True, separators=(",", ":"))
        c.execute("INSERT INTO finance_entries VALUES(?,?,1,0,?,?,?)",
                  (id_, kind, encoded, stamp, stamp))
        if kind == "account":
            for cfg in data["currencies"]:
                c.execute("INSERT INTO finance_endpoints VALUES(?,?,?)",
                          (cfg["id"], id_, cfg["currency"]))
        if kind == "transaction":
            for side, sign in (("from", -1), ("to", 1)):
                leg = data[side]
                if leg:
                    units = storage(leg)["amount"]
                    c.execute("INSERT INTO finance_postings VALUES(?,?,?,?)",
                              (id_, leg["endpoint"], data["date"], sign * units))
                    balances[leg["endpoint"]] += sign * units
        reference = c.execute("SELECT coalesce(max(sequence),0) FROM object_changes").fetchone()[0]
        encoded_snapshot = json.dumps(storage(snapshot), ensure_ascii=False, sort_keys=True, separators=(",", ":"))
        sequence = c.execute("INSERT INTO object_changes(entity_type,finance_id,version,deleted,finance_data,receipt_namespace) VALUES('finance',?,1,0,?,'perf')",
                             (id_, encoded_snapshot)).lastrowid
        request = {"request_id": id_, "id": id_, "base_version": 0, "operation": operation}
        response = {"finance": snapshot, "sequence": sequence, "reference_sequence": reference}
        if operation["type"] in ("create_bill", "skip_bill"):
            response["changes"] = [{"sequence": sequence, "finance": snapshot}]
        if not record_receipt:
            return sequence, snapshot, reference
        c.execute("INSERT INTO finance_requests(receipt_namespace,request_id,request_json,response_status,response_json,reference_sequence,as_of) VALUES(?,?,?,200,?,?,?)",
                  ("perf", id_, encode(request), encode(response), reference, stamp))
        return sequence, snapshot, reference

    data = {"type": "account", "name": "synthetic finance", "currencies": [
        {"id": "perf-cny", "currency": "CNY", "initial": "0", "start_date": "1900-01-01"},
        {"id": "perf-usd", "currency": "USD", "initial": "0", "start_date": "1900-01-01"}]}
    insert("finance-account", data, {"type": "put", "data": data})
    for i in range(n):
        kind = ("income", "expense", "transfer", "adjustment")[i % 4]
        day = (dt.date(1900, 1, 1) + dt.timedelta(days=i // 2)).isoformat() if i % 2 == 0 else (DAY + dt.timedelta(days=i % 20)).isoformat()
        amount = "0.004"
        data = {"type": "transaction", "kind": kind, "date": day, "minute": "12:34",
                "from": None if kind in ("income", "adjustment") else {"endpoint": "perf-cny", "amount": amount},
                "to": {"endpoint": "perf-usd" if kind == "transfer" else "perf-cny", "amount": amount} if kind != "expense" else None,
                "category": "漏记补记" if kind == "adjustment" else "synthetic", "note": "synthetic finance",
                "included_in_budget": kind != "adjustment"}
        if kind == "adjustment":
            operation = {"type": "adjust", "endpoint": "perf-cny", "account_version": 1,
                         "expected_balance": decimal(balances["perf-cny"]),
                         "target_balance": decimal(balances["perf-cny"] + 400_000),
                         "date": day, "minute": "12:34", "note": "synthetic finance"}
        else:
            operation = {"type": "put", "data": data}
        insert(f"finance-{i:06}", data, operation)
    data = {"type": "budget", "month": "2026-10", "currency": "CNY", "limit": "500"}
    insert("finance-budget", data, {"type": "put", "data": data})
    # Immutable monthly facts, including multi-authority receipts. All amounts
    # remain exact strings/integers, and the normal strict backup checks them.
    number = {"daily": 16, "large": 250, "near": 900}[profile]
    def bill_id(tag, plan, month):
        return hashlib.sha256(f"{tag}\0{plan}\0{month}".encode()).hexdigest()
    for i in range(number):
        plan = f"bill-{i:04}"
        terms = {"name": "synthetic monthly", "day": 31, "kind": "expense", "currency": "CNY",
                 "endpoint": "perf-cny", "amount": "0.00000001", "category": "synthetic",
                 "note": "scale monthly", "included_in_budget": True}
        data = {"type": "bill_plan", "start_month": "0001-01", "revisions": [
            {"from_month": "0001-01", "terms": terms, "end_date": None}], "ended_on": None}
        insert(plan, data, {"type": "create_bill", "start_month": "0001-01", "terms": terms, "end_date": None})
        for position in range(24):
            month = f"{position // 12 + 1:04}-{position % 12 + 1:02}"
            year, mon = map(int, month.split("-"))
            next_month = dt.date(year + mon // 12, mon % 12 + 1, 1)
            due = (next_month - dt.timedelta(days=1)).isoformat()
            id_ = bill_id("bill-period-v1", plan, month)
            if position % 2:
                data = {"type": "bill_period", "plan_id": plan, "month": month, "due_date": due,
                        "plan_version": 1, "terms": terms, "handled_at": stamp, "handling": {"status": "skipped"}}
                insert(id_, data, {"type": "skip_bill", "plan_id": plan, "plan_version": 1, "month": month})
            else:
                txid = bill_id("bill-transaction-v1", plan, month)
                actual = {"kind": "expense", "date": "2026-10-01", "minute": "23:59",
                          "from": {"endpoint": "perf-cny", "amount": "0.00000001"}, "to": None,
                          "category": "synthetic", "note": "scale monthly", "included_in_budget": True}
                tx_data = {"type": "transaction", **actual}
                txseq, txsnapshot, reference = insert(txid, tx_data, {"type": "put", "data": tx_data}, False)
                data = {"type": "bill_period", "plan_id": plan, "month": month, "due_date": due,
                        "plan_version": 1, "terms": terms, "handled_at": stamp,
                        "handling": {"status": "confirmed", "transaction_id": txid, "actual": actual}}
                operation = {"type": "confirm_bill", "plan_id": plan, "plan_version": 1,
                             "month": month, "account_version": 1, "transaction": actual}
                seq, snapshot, _ = insert(id_, data, operation, False)
                request = {"request_id": id_, "id": id_, "base_version": 0, "operation": operation}
                response = {"finance": snapshot, "sequence": seq, "reference_sequence": reference,
                            "changes": [{"sequence": txseq, "finance": txsnapshot}, {"sequence": seq, "finance": snapshot}]}
                c.execute("INSERT INTO finance_requests(receipt_namespace,request_id,request_json,response_status,response_json,reference_sequence,as_of) VALUES(?,?,?,200,?,?,?)",
                          ("perf", id_, encode(request), encode(response), reference, stamp))


def counts(db):
    c = sqlite3.connect(db)
    result = {table: c.execute("SELECT count(*) FROM " + table).fetchone()[0] for table in
              ("events", "calendar_series", "todos", "time_projects", "object_changes", "finance_entries", "finance_postings", "finance_requests")}
    result["live_todos"] = c.execute("SELECT count(*) FROM todos WHERE deleted=0").fetchone()[0]
    result["bill_plans"] = c.execute("SELECT count(*) FROM finance_entries WHERE kind='bill_plan'").fetchone()[0]
    result["bill_periods"] = c.execute("SELECT count(*) FROM finance_entries WHERE kind='bill_period'").fetchone()[0]
    result["exceptions"] = c.execute("SELECT coalesce(sum(json_array_length(data,'$.exceptions')),0) FROM calendar_series WHERE deleted=0").fetchone()[0]
    result["todo_states"] = {label: c.execute("SELECT count(*) FROM todos WHERE deleted=0 AND " + predicate).fetchone()[0]
                            for label, predicate in {
                                "neither": "plan IS NULL AND deadline IS NULL",
                                "plan_only": "plan IS NOT NULL AND deadline IS NULL",
                                "deadline_only": "plan IS NULL AND deadline IS NOT NULL",
                                "both": "plan IS NOT NULL AND deadline IS NOT NULL",
                                "completed": "completed=1",
                            }.items()}
    result["journal_mode"] = c.execute("PRAGMA journal_mode").fetchone()[0]
    c.close()
    return result


def stats(values):
    ordered = sorted(values)
    def percentile(p):
        return round(ordered[max(0, math.ceil(p * len(ordered)) - 1)], 3)
    return {"n": len(values), "p50_ms": percentile(.5), "p95_ms": percentile(.95),
            "min_ms": round(ordered[0], 3), "max_ms": round(ordered[-1], 3)}


def measure(action, n):
    values = []
    for _ in range(n):
        start = time.perf_counter()
        action()
        values.append((time.perf_counter() - start) * 1000)
    return stats(values)


def run(binary, args, env):
    result = subprocess.run([str(binary), *map(str, args)], env=env,
                            stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, timeout=300)
    if result.returncode != 0:
        raise RuntimeError("isolated CLI operation failed: " + args[0])


def profile(binary, plan_helper, name, args):
    with tempfile.TemporaryDirectory(prefix="personal-hub-performance-") as directory:
        root = Path(directory)
        root.chmod(0o700)
        db = root / "fixture.sqlite3"
        env = dict(os.environ, PERSONAL_HUB_DB_PATH=str(db), PERSONAL_HUB_BIND="127.0.0.1:0")
        env.pop("PERSONAL_HUB_PUBLIC_ORIGIN", None)
        header = root / "perf.header"
        # This private benchmark creates a real mock access key and an independent
        # synthetic HTTP session; no product credential-file provisioning exists.
        command = shlex.join([str(binary), "owner", "init"])
        initialized = subprocess.run(["script", "-qec", command, "/dev/null"], env=env,
                                     stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=30)
        keys = [line for line in initialized.stdout.splitlines() if line.startswith("phubk2_")]
        if initialized.returncode != 0 or len(keys) != 1 or len(keys[0]) != 71:
            raise RuntimeError("isolated access key initialization failed")
        token = "phub2.perf." + os.urandom(32).hex()
        with sqlite3.connect(db) as access:
            access.execute("INSERT INTO receipt_namespaces(id) VALUES('perf')")
            now = int(time.time())
            access.execute("INSERT INTO owner_sessions(token_hash,receipt_namespace,epoch,program,csrf,created_at,last_seen,expires_at) VALUES(?,'perf',1,1,?,?,?,?)",
                           (hashlib.sha256(token.encode()).digest(), os.urandom(32).hex(), now, now, now + 86400))
        header.write_text("Authorization: Bearer " + token + "\n")
        header.chmod(0o600)
        seed(db, name)
        before = counts(db)
        c = sqlite3.connect(db)
        generation = c.execute("SELECT generation FROM database_state").fetchone()[0]
        high = c.execute("SELECT max(sequence) FROM object_changes").fetchone()[0]
        queries = {
            "todo_today": "SELECT id FROM todos WHERE deleted=0 AND (json_extract(deadline,'$.date')='2026-10-26' OR (json_extract(deadline,'$.at')>='2026-10-26T00:00:00.000000000Z' AND json_extract(deadline,'$.at')<'2026-10-27T00:00:00.000000000Z')) ORDER BY id COLLATE BINARY LIMIT 10001",
            "receipt_coverage": "WITH receipts AS (SELECT json_extract(response_json,'$.sequence') AS sequence FROM project_requests WHERE response_status=200 UNION ALL SELECT json_extract(response_json,'$.sequence') AS sequence FROM todo_requests WHERE response_status=200 UNION ALL SELECT json_extract(response_json,'$.sequence') AS sequence FROM event_requests WHERE response_status=200 UNION ALL SELECT json_extract(response_json,'$.sequence') AS sequence FROM series_requests WHERE response_status=200 UNION ALL SELECT json_extract(response_json,'$.sequence') AS sequence FROM finance_requests WHERE response_status=200) SELECT count(*) FROM (SELECT sequence FROM object_changes EXCEPT SELECT sequence FROM receipts GROUP BY sequence HAVING count(*)=1)",
            "event_window": "SELECT id FROM events WHERE deleted=0 AND ((json_extract(data,'$.time.type')='timed' AND json_extract(data,'$.time.start_at')<'2026-11-01T00:00:00.000000000Z' AND json_extract(data,'$.time.end_at')>'2026-10-01T00:00:00.000000000Z') OR (json_extract(data,'$.time.type')='all_day' AND json_extract(data,'$.time.start_date')<'2026-11-01' AND json_extract(data,'$.time.end_date')>'2026-10-01'))",
        }
        queries["plan_today"] = "SELECT id FROM todos WHERE deleted=0 AND json_extract(plan,'$.start_at')<'2026-10-27T00:00:00.000000000Z' AND json_extract(plan,'$.end_at')>'2026-10-26T00:00:00.000000000Z' ORDER BY json_extract(plan,'$.start_at') COLLATE BINARY,json_extract(plan,'$.end_at') COLLATE BINARY,id COLLATE BINARY LIMIT 10001"
        queries["series_page"] = "SELECT id,version,json_extract(data,'$.event'),json_extract(data,'$.rule'),json_array_length(data,'$.exceptions') FROM calendar_series WHERE deleted=0 AND id>'' COLLATE BINARY AND (instr(lower(id),'synthetic')>0 OR instr(lower(json_extract(data,'$.event.title')),'synthetic')>0 OR instr(lower(coalesce(json_extract(data,'$.event.description'),'')),'synthetic')>0 OR instr(lower(coalesce(json_extract(data,'$.event.location'),'')),'synthetic')>0) ORDER BY id COLLATE BINARY LIMIT 26"
        queries["event_keyword"] = queries["event_window"] + " AND (instr(lower(json_extract(data,'$.title')),'synthetic')>0 OR instr(lower(coalesce(json_extract(data,'$.description'),'')),'synthetic')>0 OR instr(lower(coalesce(json_extract(data,'$.location'),'')),'synthetic')>0)"
        queries["legacy_receipt_coverage"] = "SELECT count(*) FROM object_changes c WHERE " + " + ".join("(SELECT count(*) FROM " + table + " r WHERE r.response_status=200 AND json_extract(r.response_json,'$.sequence')=c.sequence)" for table in ("project_requests", "todo_requests", "event_requests", "series_requests", "finance_requests")) + "!=1"
        queries["finance_dates"] = "SELECT id FROM finance_entries INDEXED BY finance_dates WHERE kind='transaction' AND deleted=0 AND json_extract(data,'$.date')>='2026-10-01' AND json_extract(data,'$.date')<='2026-10-20' ORDER BY json_extract(data,'$.date') DESC,json_extract(data,'$.minute') DESC,id LIMIT 100001"
        queries["finance_endpoint"] = "SELECT date,delta FROM finance_postings WHERE endpoint_id='perf-cny' ORDER BY date,transaction_id"
        queries["finance_category_seek"] = "SELECT min(json_extract(data,'$.category')) FROM finance_entries INDEXED BY finance_categories WHERE kind='transaction' AND deleted=0 AND json_extract(data,'$.category')>'a'"
        queries["receipt_coverage"] = queries["receipt_coverage"].replace("FROM finance_requests WHERE response_status=200", "FROM finance_requests WHERE response_status=200 AND json_type(response_json,'$.changes') IS NULL UNION ALL SELECT json_extract(j.value,'$.sequence') AS sequence FROM finance_requests r,json_each(r.response_json,'$.changes') j WHERE r.response_status=200")
        queries["bill_plan_page"] = "SELECT id FROM finance_entries WHERE kind='bill_plan' AND deleted=0 AND id>'' ORDER BY id LIMIT 26"
        queries["bill_period_page"] = "SELECT id FROM finance_entries INDEXED BY finance_period_dates WHERE kind='bill_period' AND json_extract(data,'$.due_date')>='0001-01-01' ORDER BY json_extract(data,'$.due_date'),id LIMIT 26"
        queries["history_exact"] = "SELECT sequence FROM object_changes WHERE project_id='r-000000' AND version=1 ORDER BY version DESC LIMIT 1"
        queries["history_latest"] = "SELECT sequence FROM object_changes WHERE project_id='r-000000' ORDER BY version DESC LIMIT 1"
        plan_result = subprocess.run([str(plan_helper), str(db)], input=encode(queries), text=True, capture_output=True, check=True)
        inspection = json.loads(plan_result.stdout)
        plans = inspection["plans"]
        c.close()
        headers = {"Authorization": header.read_text().strip().split(": ", 1)[1],
                   "X-Personal-Hub-Generation": generation, "X-Personal-Hub-Sync-Protocol": "16"}
        log = open(root / "server.log", "w+")
        process = subprocess.Popen([str(binary)], env=env, cwd=root, stdout=subprocess.DEVNULL, stderr=log)
        try:
            address = None
            for _ in range(500):
                if process.poll() is not None:
                    raise RuntimeError("isolated server exited before readiness")
                log.flush()
                for line in (root / "server.log").read_text().splitlines():
                    if "HTTP server listening address=" in line:
                        address = line.split("address=", 1)[1].strip()
                        break
                if address:
                    break
                time.sleep(.02)
            if not address:
                raise RuntimeError("isolated server startup timeout")
            host, port = address.rsplit(":", 1)

            if args.serve_browser:
                invite = subprocess.run([str(binary), "entry", "invite"],
                                        env=dict(env, PERSONAL_HUB_BIND=address), cwd=root,
                                        capture_output=True, check=True, timeout=30)
                (root / "ui-invite.url").write_bytes(invite.stdout)
                (root / "ui-owner.key").write_text(keys[0])
                print(f"Isolated browser fixture: {root}; open ui-invite.url, sign in with ui-owner.key, then visit http://{address}/calendar", flush=True)
                while process.poll() is None:
                    time.sleep(.25)
                return None

            def api(path, method="GET", body=None):
                connection = http.client.HTTPConnection(host, int(port), timeout=300)
                try:
                    h = dict(headers)
                    if body is not None:
                        h["Content-Type"] = "application/json"
                    connection.request(method, path, body=None if body is None else encode(body), headers=h)
                    response = connection.getresponse()
                    raw = response.read()
                    if response.status != 200:
                        raise RuntimeError(f"isolated HTTP operation returned {response.status}")
                    return json.loads(raw)
                finally:
                    connection.close()

            paths = {
                "calendar_month": "/events?start_date=2026-10-01&end_date=2026-11-01&time_zone=UTC",
                "calendar_week": "/events?start_date=2026-10-19&end_date=2026-10-26&time_zone=America%2FNew_York",
                "todo_today": "/todos?due=today&status=incomplete&time_zone=UTC",
                "plan_today": "/todos?plan=today&time_zone=UTC",
                "plan_unplanned": "/todos?plan=none&time_zone=UTC",
                "plan_today_overdue": "/todos?plan=today&due=overdue&status=incomplete&time_zone=UTC",
                "plan_today_no_due_completed": "/todos?plan=today&due=none&status=completed&time_zone=UTC",
                "todo_overdue": "/todos?due=overdue&time_zone=UTC",
                "sync_incremental_200": f"/sync/changes?after={max(0, high-200)}&limit=200",
                "time_current": "/sync/modules/time/changes?current=true&after=0&limit=200",
            }
            paths.update({
                "calendar_events_only": paths["calendar_month"] + "&categories=events",
                "calendar_plans_only": paths["calendar_month"] + "&categories=todo_plans",
                "calendar_deadlines_only": paths["calendar_month"] + "&categories=todo_deadlines",
                "calendar_two_roles": paths["calendar_month"] + "&categories=todo_plans,todo_deadlines",
                "calendar_keyword_common": paths["calendar_month"] + "&q=SYnthetic",
                "calendar_keyword_empty": paths["calendar_month"] + "&q=no-such-literal",
                "calendar_plan_keyword": paths["calendar_month"] + "&categories=todo_plans&q=synthetic",
                "series_first_page": "/event-series?limit=25",
                "series_keyword": "/event-series?limit=25&q=SYnthetic",
                "series_keyword_empty": "/event-series?limit=25&q=no-such-series",
                "series_exceptions": "/event-series/s-000000/exceptions",
            })
            paths.update({
                "finance_all": "/finance/transactions?limit=25",
                "finance_month": "/finance/month?month=2026-10",
                "finance_filtered": "/finance/transactions?start_date=2026-10-01&end_date=2026-10-20&types=expense&note=synthetic&currency=CNY&exact_amount=0.004",
                "finance_accounts": "/finance/accounts?limit=100",
                "finance_categories": "/finance/categories",
                "bill_plans": "/finance/bills?limit=25",
                "bill_overdue": "/finance/bill-periods?status=overdue&limit=25",
                "bill_processed": "/finance/bill-periods?status=processed&limit=25",
                "bill_future_window": "/finance/bill-periods?status=future&start_date=9999-12-01&limit=25",
                "bill_long_overdue": "/finance/bill-periods?status=overdue&plan_id=bill-0000&limit=25",
                "bill_far_detail": "/finance/bills/bill-0000/periods/9999-12",
            })
            metrics = {}
            result_counts = {}
            references = {}
            for label, path in paths.items():
                begin = time.perf_counter()
                response = api(path)
                first = (time.perf_counter() - begin) * 1000
                if "reference" in response:
                    references[label] = response["reference"]
                result_counts[label] = (len(response["events"]) + len(response["todos"]) + len(response["todo_plans"]) if "events" in response
                                        else len(response["periods"]) if "periods" in response
                                        else len(response["plans"]) if "plans" in response
                                        else len(response["series"]) if isinstance(response.get("series"), list)
                                        else len(response["series"]["data"]["exceptions"]) if "series" in response
                                        else len(response.get("transactions", response.get("accounts", response.get("currencies", response.get("categories", response.get("todos", response.get("changes", []))))))))
                metrics[label] = {"first_ms": round(first, 3), "warm": measure(lambda p=path: api(p), args.samples)}
                if "examined" in response:
                    result_counts[label + "_examined"] = response["examined"]
            def baseline():
                cursor = 0
                while True:
                    page = api(f"/sync/changes?after={cursor}&limit=200")
                    cursor = page["next_cursor"]
                    if not page["has_more"]:
                        return
            metrics["sync_full_baseline"] = measure(baseline, args.baseline_samples)
            def series_pages():
                after = ""
                while True:
                    page = api("/event-series?limit=100" + ("&after=" + after if after else ""))
                    if not page["has_more"]:
                        return
                    after = page["next_after"]
            metrics["series_all_summaries"] = measure(series_pages, args.baseline_samples)
            api("/todos", "POST", {"request_id": "writer", "id": "writer", "base_version": 0, "title": "synthetic"})
            version = 1
            def write():
                nonlocal version
                api("/todos/writer", "PATCH", {"request_id": f"writer-{version}",
                    "base_version": version, "plan": {
                        "start_at": "2026-10-26T09:00:00.000000000Z",
                        "end_at": "2026-10-26T10:00:00.000000000Z", "time_zone": "UTC"}})
                version += 1
            latencies = {key: [] for key in ("month_read", "todo_read", "sync_read", "plan_write")}
            with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
                for _ in range(args.samples):
                    jobs = [("month_read", lambda: api(paths["calendar_month"])),
                            ("todo_read", lambda: api(paths["plan_today_overdue"])),
                            ("sync_read", lambda: api(paths["sync_incremental_200"])), ("plan_write", write)]
                    def timed(job):
                        label, action = job
                        start = time.perf_counter()
                        action()
                        return label, (time.perf_counter() - start) * 1000
                    for future in [pool.submit(timed, job) for job in jobs]:
                        label, elapsed = future.result()
                        latencies[label].append(elapsed)
            metrics["concurrent_4"] = {label: stats(values) for label, values in latencies.items()}
            # A second representative mix includes actual restore writes.
            # Cancel outside the measured round, then restore the same stable slot.
            api("/event-series", "POST", {"request_id":"restore-writer","id":"restore-writer","base_version":0,
                "data":event(DAY), "rule":{"frequency":"daily","interval":1,"weekdays":[],
                    "ending":{"type":"count","count":1}}})
            series_version = 1
            management = {key: [] for key in ("category_keyword", "series_page", "sync_read", "restore_write")}
            with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
                for round_ in range(args.samples):
                    api("/event-series/restore-writer/instances/0", "DELETE",
                        {"request_id":f"cancel-{round_}","base_version":series_version})
                    series_version += 1
                    jobs = [
                        ("category_keyword", lambda: api(paths["calendar_plan_keyword"])),
                        ("series_page", lambda: api(paths["series_first_page"])),
                        ("sync_read", lambda: api(paths["sync_incremental_200"])),
                        ("restore_write", lambda: api("/event-series/restore-writer/instances/0/restore","POST",
                            {"request_id":f"restore-{round_}","base_version":series_version}))]
                    for future in [pool.submit(timed, job) for job in jobs]:
                        label, elapsed = future.result()
                        management[label].append(elapsed)
                    series_version += 1
            metrics["concurrent_management_4"] = {label:stats(values) for label,values in management.items()}
            finance_write_version = 0
            def finance_write():
                nonlocal finance_write_version
                key = "finance-write-" + str(finance_write_version)
                data = {"type":"transaction","kind":"income","date":"2026-10-01","minute":"12:34","from":None,
                        "to":{"endpoint":"perf-cny","amount":"0.00000001"},"category":"synthetic","note":"scale write","included_in_budget":True}
                api("/finance/commands","POST",{"request_id":key,"id":key,"base_version":0,"operation":{"type":"put","data":data}})
                finance_write_version += 1
            metrics["finance_write"] = measure(finance_write,args.samples)
            bill_position = 0
            def bill_confirm():
                nonlocal bill_position
                month = f"{3 + bill_position // 12:04}-{bill_position % 12 + 1:02}"
                p = api("/finance/bills/bill-0000/periods/" + month)
                operation = {"type": "confirm_bill", "plan_id": "bill-0000", "plan_version": 1,
                    "month": month, "account_version": 1, "transaction": {"kind": "expense",
                    "date": "2026-10-01", "minute": "23:59", "from": {"endpoint": "perf-cny", "amount": "0.00000001"},
                    "to": None, "category": "synthetic", "note": "scale confirmation", "included_in_budget": True}}
                api("/finance/commands", "POST", {"request_id": f"bill-write-{bill_position}",
                    "id": p["period"]["id"], "base_version": 0, "operation": operation})
                bill_position += 1
            metrics["bill_manual_confirm_with_detail"] = measure(bill_confirm, args.samples)
            def bill_pages():
                path = "/finance/bill-periods?status=processed&limit=100"
                while True:
                    page = api(path)
                    if not page["has_more"]:
                        return
                    nxt = page["next"]
                    path = ("/finance/bill-periods?status=processed&limit=100&after_date=" + nxt["after_date"] +
                            "&after_id=" + nxt["after_id"] + "&at_sequence=" + str(page["reference_sequence"]) +
                            "&at_today=" + page["reference"]["today"])
            metrics["bill_all_processed_pages"] = measure(bill_pages, args.baseline_samples)
            creates, checks = [], []
            for i in range(args.backup_samples):
                target = root / f"backup-{i}"
                start = time.perf_counter()
                run(binary, ["backup", "create", db, target], env)
                creates.append((time.perf_counter() - start) * 1000)
                start = time.perf_counter()
                run(binary, ["backup", "check", target], env)
                checks.append((time.perf_counter() - start) * 1000)
            metrics["backup_create"] = stats(creates)
            metrics["backup_strict_check"] = stats(checks)
            return {"profile": name, "counts_before": before, "counts_after": counts(db),
                    "result_counts": result_counts, "query_references": references, "metrics": metrics, "query_plans": plans,
                    "sqlite_application": inspection["sqlite_version"]}
        finally:
            if process.poll() is None:
                process.send_signal(signal.SIGINT)
                try:
                    process.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
            log.close()
            if process.returncode != 0:
                raise RuntimeError("isolated server did not exit successfully")
            if (root / "data").exists():
                raise RuntimeError("unexpected default database directory")


def build_plan_helper(output):
    result = subprocess.run(["cargo", "build", "--release", "--locked", "--message-format=json"],
                            cwd=ROOT, text=True, capture_output=True, check=True)
    libraries = {}
    for line in result.stdout.splitlines():
        artifact = json.loads(line)
        if artifact.get("reason") == "compiler-artifact" and artifact["target"]["name"] in ("rusqlite", "serde_json"):
            libraries[artifact["target"]["name"]] = next(path for path in artifact["filenames"] if path.endswith(".rlib"))
    command = ["rustc", "--edition=2024", "-O", str(ROOT / "scripts/performance-query-plan.rs"),
               "-L", "dependency=" + str(ROOT / "target/release/deps"), "-o", str(output)]
    for name, path in libraries.items():
        command += ["--extern", name + "=" + path]
    subprocess.run(command, cwd=ROOT, check=True)
    return output


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--serve-browser", choices=PROFILES,
                   help="serve one identical synthetic profile until interrupted; all fixtures still cleaned")
    p.add_argument("--binary", type=Path, default=ROOT / "target/release/personal-hub")
    p.add_argument("--profiles", nargs="+", choices=PROFILES, default=list(PROFILES))
    p.add_argument("--samples", type=int, default=25)
    p.add_argument("--baseline-samples", type=int, default=5)
    p.add_argument("--backup-samples", type=int, default=3)
    args = p.parse_args()
    if min(args.samples, args.baseline_samples, args.backup_samples) < 1:
        p.error("sample counts must be positive")
    binary = args.binary.resolve(strict=True)
    output = {"method": "release --locked; process-first then warm OS cache; loopback HTTP including JSON decode; no browser rendering; no cache flush",
              "utc": dt.datetime.now(dt.timezone.utc).isoformat(),
              "environment": {"platform": platform.platform(), "cpu_count": os.cpu_count(),
                              "sqlite_python": sqlite3.sqlite_version, "python": platform.python_version(),
                              "rustc": subprocess.check_output(["rustc", "--version"], text=True).strip()},
              "profiles": []}
    with tempfile.TemporaryDirectory(prefix="personal-hub-performance-helper-") as helper_dir:
        plan_helper = build_plan_helper(Path(helper_dir) / "query-plan")
        for name in ([args.serve_browser] if args.serve_browser else args.profiles):
            print("Measuring synthetic profile: " + name, file=sys.stderr, flush=True)
            output["profiles"].append(profile(binary, plan_helper, name, args))
        if not args.serve_browser:
            print(json.dumps(output, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, lambda signum, frame: sys.exit(128 + signum))
    main()
