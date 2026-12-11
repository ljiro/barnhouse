#!/usr/bin/env python3
"""Replay the agent-access prior over recorded activity (Phase 37d).

WEAK EVIDENCE. The evaluation tasks carry no usage history, so the prior
cannot be judged offline. This script asks a narrower question of a real
workspace: for each context packet a session compiled, would ordering the
packet's own files with the prior (computed from activity recorded *before*
the packet, never the packet's own session) have put the files the agent
then read or edited nearer the top than the packet's order did?

Per packet it takes the files the session read or edited within the next N
activity rows (tool calls) after the packet, re-sorts the packet's file items
by `total + weight * agent_access` (stored score plus the prior; mandatory
items stay first), and scores both orders: recall@K (share of those files in
the first K file items) and reciprocal rank (first such file). Only packets
with at least one such file among their items can change; the rest are
counted and left out of the paired comparison. The packet's item set never
changes here, so tokens are identical by construction; in live use the prior
could change which items are selected, and that is NOT measured.

The prior is the one in `barnhouse-database` (`access_prior.rs`): per file,
the sum over other sessions of 0.5^(age/14 days) of the session's first
read or edit, excluding sessions that had been shown the file first (a
delivery row or an earlier stored packet of that session naming it), then
ln(1+s)/ln(1+max) over the packet's files of a repository. Limits: a
delivery row keeps only its latest time, packets are only linked to sessions
through MCP calls or `session_ref`, and the retention window
(`[activity] retention_days`) bounds the history.

Reads the database read-only; prints counts and aggregates, never paths,
task text or session ids. Run it only on a workspace you own.

Usage: python3 -I -B access-prior-replay.py --db PATH [--workspace ID]
           [--weight 0.2] [--window 20] [--k 10] [--half-life 14]
           [--min-packets 30] [--min-sessions 5]
"""

import argparse
import json
import math
import random
import sqlite3
import sys
from datetime import datetime, timezone

SHOWN_KINDS = ("file_read", "file_edit")


def when(text):
    return datetime.fromisoformat(text.replace("Z", "+00:00")).astimezone(timezone.utc).timestamp()


def load(con, workspace):
    con.row_factory = sqlite3.Row
    if workspace is None:
        rows = con.execute("SELECT id FROM workspaces").fetchall()
        if len(rows) != 1:
            sys.exit("several workspaces in this database: pass --workspace ID")
        workspace = rows[0]["id"]
    activity = con.execute(
        "SELECT id, occurred_at, kind, session_id, target, packet_id FROM activity "
        "WHERE workspace_id = ? ORDER BY id",
        (workspace,),
    ).fetchall()
    packets = con.execute(
        "SELECT id, session_ref, packet_json, created_at FROM context_packets "
        "WHERE workspace_id = ? ORDER BY created_at",
        (workspace,),
    ).fetchall()
    sessions = {
        r["external_id"]: r["id"]
        for r in con.execute(
            "SELECT id, external_id FROM agent_sessions WHERE workspace_id = ?", (workspace,)
        )
    }
    deliveries = con.execute(
        "SELECT d.session_id, d.item_key, d.delivered_at FROM context_deliveries d "
        "JOIN agent_sessions s ON s.id = d.session_id WHERE s.workspace_id = ? "
        "AND substr(d.item_key, 1, 5) = 'file:'",
        (workspace,),
    ).fetchall()
    return activity, packets, sessions, deliveries


def file_items(packet_json):
    """`(repo, path, total, mandatory)` per distinct file, in stored order."""
    items, seen = [], set()
    for item in json.loads(packet_json).get("items", []):
        e = item.get("evidence")
        if not e or not e.get("path"):
            continue
        key = (e["repository_id"], e["path"])
        if key in seen:
            continue
        seen.add(key)
        items.append((*key, item["score"]["total"], bool(item.get("mandatory"))))
    return items


def metrics(order, targets, k):
    hits = [i for i, key in enumerate(order) if key in targets]
    recall = len([i for i in hits if i < k]) / len(targets)
    rr = 1.0 / (hits[0] + 1) if hits else 0.0
    return recall, rr


def paired(diffs, rng, resamples=2000, flips=20000):
    n = len(diffs)
    mean = sum(diffs) / n
    boots = sorted(sum(rng.choice(diffs) for _ in range(n)) / n for _ in range(resamples))
    lo, hi = boots[int(0.025 * resamples)], boots[int(0.975 * resamples) - 1]
    extreme = sum(
        abs(sum(d if rng.random() < 0.5 else -d for d in diffs) / n) >= abs(mean) - 1e-12
        for _ in range(flips)
    )
    p = (extreme + 1) / (flips + 1)
    verdict = "no change"
    if p < 0.05 and (lo > 0 or hi < 0):
        verdict = "better" if mean > 0 else "worse"
    return mean, lo, hi, p, verdict


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--db", required=True)
    ap.add_argument("--workspace")
    ap.add_argument("--weight", type=float, default=0.2)
    ap.add_argument("--window", type=int, default=20)
    ap.add_argument("--k", type=int, default=10)
    ap.add_argument("--half-life", type=float, default=14.0)
    ap.add_argument("--min-packets", type=int, default=30)
    ap.add_argument("--min-sessions", type=int, default=5)
    args = ap.parse_args()

    con = sqlite3.connect(f"file:{args.db}?mode=ro", uri=True)
    activity, packets, ext_to_session, deliveries = load(con, args.workspace)

    # Which session looked at which packet.
    packet_session = {}
    for r in activity:
        if r["packet_id"] and r["session_id"]:
            packet_session.setdefault(r["packet_id"], r["session_id"])
    for p in packets:
        if p["id"] not in packet_session and p["session_ref"] in ext_to_session:
            packet_session[p["id"]] = ext_to_session[p["session_ref"]]

    # First read/edit of each file by each session, and what each session saw.
    first = {}  # (session, repo, path) -> time
    for r in activity:
        if r["kind"] in SHOWN_KINDS and r["session_id"] and r["target"]:
            repo, _, path = r["target"].partition(":")
            key = (r["session_id"], repo, path)
            t = when(r["occurred_at"])
            if key not in first or t < first[key]:
                first[key] = t
    delivered = {}
    for d in deliveries:
        repo, _, path = d["item_key"][5:].partition(":")
        delivered[(d["session_id"], repo, path)] = when(d["delivered_at"])
    packet_files = {}
    for p in packets:
        packet_files[p["id"]] = (
            when(p["created_at"]),
            {(repo, path) for repo, path, _, _ in file_items(p["packet_json"])},
        )
    shown_by_session = {}
    for pid, session in packet_session.items():
        if pid in packet_files:
            shown_by_session.setdefault(session, []).append(packet_files[pid])

    def counted(session, repo, path, t):
        """Not shown to that session at or before its first read."""
        if delivered.get((session, repo, path), math.inf) <= t:
            return False
        return not any(
            created <= t and (repo, path) in files
            for created, files in shown_by_session.get(session, [])
        )

    by_file = {}
    for (session, repo, path), t in first.items():
        by_file.setdefault((repo, path), []).append((session, t))

    rows_by_session = {}
    for i, r in enumerate(activity):
        if r["session_id"]:
            rows_by_session.setdefault(r["session_id"], []).append(r)

    n_packets = len(packet_session)
    sessions = set(packet_session.values())
    base, with_prior = [], []
    with_targets = informative = 0
    for p in packets:
        session = packet_session.get(p["id"])
        if session is None:
            continue
        at = when(p["created_at"])
        items = file_items(p["packet_json"])
        after = [
            r
            for r in rows_by_session.get(session, [])
            if when(r["occurred_at"]) > at and r["kind"] in SHOWN_KINDS + ("tool_used", "tool_call")
        ][: args.window]
        targets = set()
        for r in after:
            if r["kind"] in SHOWN_KINDS and r["target"]:
                repo, _, path = r["target"].partition(":")
                targets.add((repo, path))
        if not targets:
            continue
        with_targets += 1
        if not any((repo, path) in targets for repo, path, _, _ in items):
            continue
        informative += 1
        # The prior from activity before this packet, other sessions only.
        raw = {}
        for repo, path, _, _ in items:
            s = 0.0
            for other, t in by_file.get((repo, path), []):
                if other == session or t >= at or not counted(other, repo, path, t):
                    continue
                s += 0.5 ** ((at - t) / 86400.0 / args.half_life)
            if s > 0:
                raw[(repo, path)] = s
        top = {}
        for (repo, _), s in raw.items():
            top[repo] = max(top.get(repo, 0.0), s)
        prior = {key: math.log1p(s) / math.log1p(top[key[0]]) for key, s in raw.items()}
        order0 = sorted(range(len(items)), key=lambda i: (not items[i][3], i))
        order1 = sorted(
            range(len(items)),
            key=lambda i: (
                not items[i][3],
                -(items[i][2] + args.weight * prior.get(items[i][:2], 0.0)),
                i,
            ),
        )
        base.append(metrics([items[i][:2] for i in order0], targets, args.k))
        with_prior.append(metrics([items[i][:2] for i in order1], targets, args.k))

    print(f"packets linked to a session: {n_packets}; sessions: {len(sessions)}")
    print(f"packets followed by a file read/edit within {args.window} rows: {with_targets}")
    print(f"... and naming at least one of those files among their items: {informative}")
    if informative < args.min_packets or len(sessions) < args.min_sessions:
        print(
            f"TOO LITTLE ACTIVITY (needs {args.min_packets} informative packets in "
            f"{args.min_sessions} sessions): no comparison made."
        )
        return
    rng = random.Random(37)
    print(f"weight {args.weight}, recall@{args.k} and reciprocal rank, packet's own item set")
    changed = sum(1 for a, b in zip(base, with_prior) if a != b)
    print(f"packets whose scores changed: {changed} of {informative}")
    for name, idx in (("recall@k", 0), ("MRR", 1)):
        b = [m[idx] for m in base]
        w = [m[idx] for m in with_prior]
        mean, lo, hi, p, verdict = paired([y - x for x, y in zip(b, w)], rng)
        print(
            f"{name}: {sum(b)/len(b):.3f} -> {sum(w)/len(w):.3f}  diff {mean:+.3f} "
            f"[{lo:+.3f}, {hi:+.3f}]  p={p:.3f}  {verdict}"
        )
    print("tokens: unchanged by construction (same items); live selection effects not measured")


if __name__ == "__main__":
    main()
