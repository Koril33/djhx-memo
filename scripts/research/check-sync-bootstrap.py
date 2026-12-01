#!/usr/bin/env python3
"""Synthetic SQLite model for the sync-bootstrap proposal, not product tests.

Uses the published server/core migrations; no network, accounts, or existing DBs.
"""

import json
import random
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from contextlib import closing
from datetime import datetime, timedelta, timezone
from pathlib import Path
from uuid import UUID


ROOT = Path(__file__).resolve().parents[2]
USER, PEER = "fixture-a", "fixture-b"
START = datetime(2025, 1, 1, tzinfo=timezone.utc)


def encoded(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def stamp(seq):
    return (START + timedelta(seconds=seq)).isoformat(timespec="milliseconds").replace("+00:00", "Z")


def open_db(path, migrations=None):
    db = sqlite3.connect(path, isolation_level=None)
    db.execute("PRAGMA journal_mode=WAL")
    db.execute("PRAGMA foreign_keys=ON")
    if migrations:
        for sql in sorted((ROOT / migrations).glob("*.sql")):
            db.executescript(sql.read_text(encoding="utf-8"))
    return db


def head(db, user=USER):
    return db.execute("SELECT head_seq FROM user_sync_state WHERE user_id=?", (user,)).fetchone()[0]


def write(db, number, content, *, user=USER, state="active", conflict=None):
    """Minimal writer for synthetic fixtures (not the server's conflict resolver)."""
    id_ = str(UUID(int=number))
    db.execute("BEGIN IMMEDIATE")
    old = db.execute("SELECT rev,created_at,purged FROM notes WHERE user_id=? AND id=?", (user, id_)).fetchone()
    assert not old or not old[2], "fixture must never revive a purge"
    seq = head(db, user) + 1
    n = dict(id=id_, content=content if state != "purged" else "", deleted=state != "active",
             purged=state == "purged", rev=str(old[0] + 1 if old else 1), seq=str(seq),
             created_at=old[1] if old else stamp(seq), updated_at=stamp(seq),
             conflict=conflict if state != "purged" else None)
    db.execute("""INSERT INTO notes(user_id,id,content,deleted,purged,rev,seq,created_at,updated_at,conflict)
                  VALUES(?,?,?,?,?,?,?,?,?,?) ON CONFLICT(user_id,id) DO UPDATE SET
                  content=excluded.content,deleted=excluded.deleted,purged=excluded.purged,rev=excluded.rev,
                  seq=excluded.seq,updated_at=excluded.updated_at,conflict=excluded.conflict""",
               (user, id_, n["content"], n["deleted"], n["purged"], int(n["rev"]), seq,
                n["created_at"], n["updated_at"], encoded(n["conflict"]) if n["conflict"] else None))
    db.execute("INSERT INTO changes VALUES(?,?,?)", (user, seq, encoded(n)))
    db.execute("UPDATE user_sync_state SET head_seq=? WHERE user_id=?", (seq, user))
    db.execute("COMMIT")
    return n


def current(db, bound=None, *, user=USER):
    sql = "SELECT id,content,deleted,purged,rev,seq,created_at,updated_at,conflict FROM notes WHERE user_id=?"
    params = (user,) if bound is None else (user, bound)
    if bound is not None:
        sql += " AND seq<=?"
    return [dict(id=id_, content=text, deleted=bool(deleted), purged=bool(purged), rev=str(rev), seq=str(seq),
                 created_at=created, updated_at=updated, conflict=json.loads(meta) if meta else None)
            for id_, text, deleted, purged, rev, seq, created, updated, meta
            in db.execute(sql + " ORDER BY id", params)]


def snapshot(db, after_head=lambda: None):
    db.execute("BEGIN")
    upper = head(db)  # First read pins the WAL snapshot.
    after_head()
    rows = current(db)
    db.execute("COMMIT")
    return upper, rows


def pages(db, start, end, limit=50):
    cursor = start
    while cursor < end:
        raw = db.execute("SELECT snapshot FROM changes WHERE user_id=? AND seq>? AND seq<=? ORDER BY seq LIMIT ?",
                         (USER, cursor, end, limit)).fetchall()
        page = [json.loads(row[0]) for row in raw]
        assert [int(n["seq"]) for n in page] == list(range(cursor + 1, cursor + 1 + len(page)))
        assert page
        yield page
        cursor = int(page[-1]["seq"])


def reduce_notes(notes, updates):
    """Stage authoritative rows by ID; fixtures have no local outbox."""
    for n in updates:
        previous = notes.get(n["id"])
        if previous is not None:
            assert int(previous["rev"]) < int(n["rev"]) and not previous["purged"]
        notes[n["id"]] = n
    return notes


class BootstrapModel(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="memo-bootstrap-model-")
        self.addCleanup(tmp.cleanup)
        self.temp = Path(tmp.name)
        self.path = self.temp / "server.sqlite"
        self.writer = open_db(self.path, "server/migrations")
        self.addCleanup(self.writer.close)
        for name in (USER, PEER):
            self.writer.execute("INSERT INTO users VALUES(?,?,?,?)", (name, name, "unused", stamp(0)))
            self.writer.execute("INSERT INTO user_sync_state(user_id) VALUES(?)", (name,))

    def test_snapshot_pins_head_and_rows_and_wrong_query_loses_baseline_row(self):
        first = write(self.writer, 1, "first")
        old = write(self.writer, 2, "old second")
        write(self.writer, 2, "other account", user=PEER)
        with closing(open_db(self.path)) as reader:
            h, rows = snapshot(reader, lambda: write(self.writer, 2, "new second"))
            self.assertEqual((h, rows), (2, [first, old]))
            # A new transaction per page over the mutable table would omit this row at H.
            self.assertEqual(current(reader, h), [first])
            self.assertEqual(current(reader, user=PEER)[0]["content"], "other account")
            self.assertEqual(head(reader), 3)

    def test_empty_account_accepts_zero_as_completed_boundary(self):
        with closing(open_db(self.path)) as reader:
            h, rows = snapshot(reader, lambda: write(self.writer, 3, "after zero"))
        self.assertEqual((h, rows), (0, []))
        self.assertEqual(len(list(pages(self.writer, h, head(self.writer)))), 1)

    def test_staged_tail_handles_trash_restore_purge_and_conflict(self):
        meta = {"source_note_id": str(UUID(int=1)), "source_device_id": str(UUID(int=999)),
                "source_device_name": "fixture-device", "source_op_id": str(UUID(int=998)),
                "reason": "stale_edit", "detected_at": stamp(4)}
        write(self.writer, 1, "restore-me", state="trash")
        write(self.writer, 2, "purge-me", state="trash")
        write(self.writer, 3, "purged-before-snapshot", state="trash")
        purged_at_h = write(self.writer, 3, "purged-before-snapshot", state="purged")
        write(self.writer, 4, "conflict-copy", conflict=meta)
        h, rows = snapshot(self.writer)
        self.assertEqual(rows[2], purged_at_h)
        self.assertEqual(rows[2]["content"], "")
        self.assertEqual(rows[3]["conflict"], meta)
        write(self.writer, 1, "restored")
        write(self.writer, 2, "purge-me", state="purged")
        c = head(self.writer)
        write(self.writer, 5, "after-c")
        staged = reduce_notes({}, rows)
        for page in pages(self.writer, h, c, limit=1):
            reduce_notes(staged, page)
        self.assertEqual(len(staged), 4)
        self.assertEqual(staged[str(UUID(int=2))]["content"], "")
        self.assertTrue(staged[str(UUID(int=2))]["purged"])
        for page in pages(self.writer, c, head(self.writer)):
            reduce_notes(staged, page)
        self.assertEqual(staged, {n["id"]: n for n in current(self.writer)})

    def test_snapshot_plus_tail_matches_full_replay_for_16_seeded_histories(self):
        for seed in range(16):
            with self.subTest(seed=seed):
                rng = random.Random(seed)
                start = seed * 32 + 100
                ids = list(range(start, start + 32))
                for i in range(125):
                    selected = rng.choice(ids)
                    state = rng.choices(("active", "trash", "purged"), weights=(16, 6, 1))[0]
                    # Purge follows a tombstone, and that ID is never reused.
                    if state == "purged":
                        write(self.writer, selected, "draft", state="trash")
                        ids.remove(selected)
                    write(self.writer, selected, f"笔记 {seed} / {i}\n", state=state)
                    if i == 52:
                        h, rows = snapshot(self.writer)
                c = head(self.writer)
                fast = reduce_notes({}, rows)
                slow = {}
                for after in pages(self.writer, h, c, limit=7):
                    reduce_notes(fast, after)
                for all_changes in pages(self.writer, 0, c):
                    reduce_notes(slow, all_changes)
                self.assertEqual(fast, slow)
                self.assertEqual(fast, {n["id"]: n for n in current(self.writer)})

    def test_activation_transaction_keeps_cursor_notes_shadows_and_fts_together(self):
        path = self.temp / "core.sqlite"
        n = write(self.writer, 1, "fixture gate marker")
        with closing(open_db(path, "core/migrations")) as client, closing(open_db(path)) as ui:
            # These two staging statements model an unpublished, already committed batch.
            client.execute("CREATE TABLE bootstrap_stage(id TEXT PRIMARY KEY,snapshot TEXT NOT NULL)")
            client.execute("INSERT INTO bootstrap_stage VALUES(?,?)", (n["id"], encoded(n)))

            def seen(db):
                return tuple(db.execute(sql).fetchone()[0] for sql in (
                    "SELECT count(*) FROM notes", "SELECT count(*) FROM note_shadows",
                    "SELECT count(*) FROM notes_fts WHERE notes_fts MATCH 'marker'",
                    "SELECT count(*) FROM sync_state WHERE key='cursor' AND value='1'",
                    "SELECT count(*) FROM bootstrap_stage"))

            for fail in (True, False):
                client.execute("BEGIN IMMEDIATE")
                client.execute("""INSERT INTO notes(id,content,deleted,generation,acknowledged,base_rev,created_at,updated_at)
                                  VALUES(?,?,0,1,1,1,?,?)""", (n["id"], n["content"], n["created_at"], n["updated_at"]))
                client.execute("INSERT INTO note_shadows SELECT * FROM bootstrap_stage")
                client.execute("INSERT INTO sync_state VALUES('cursor','1')")
                client.execute("DELETE FROM bootstrap_stage")
                self.assertEqual(seen(ui), (0, 0, 0, 0, 1))
                client.execute("ROLLBACK" if fail else "COMMIT")
                self.assertEqual(seen(ui), (0, 0, 0, 0, 1) if fail else (1, 1, 1, 1, 0))

    def test_process_exit_before_or_after_publish(self):
        path = self.temp / "crash.sqlite"
        with closing(open_db(path, "core/migrations")):
            pass
        worker = """
import os
import sqlite3
import sys

db = sqlite3.connect(sys.argv[1], isolation_level=None)
db.execute('PRAGMA synchronous=FULL')
db.execute('BEGIN IMMEDIATE')
db.execute('INSERT INTO notes(id,content,generation,created_at,updated_at) VALUES(?,?,1,?,?)',
           ('synthetic', 'crash probe', 'fixture', 'fixture'))
if sys.argv[2] == 'before':
    os._exit(21)
db.execute("INSERT INTO sync_state VALUES('cursor','1')")
db.execute('COMMIT')
os._exit(22)
"""
        for when, code, expected in (("before", 21, (0, 0)), ("after", 22, (1, 1))):
            with self.subTest(when=when):
                run = subprocess.run([sys.executable, "-c", worker, str(path), when], timeout=15)
                self.assertEqual(run.returncode, code)
                with closing(open_db(path)) as db:
                    actual = db.execute("""SELECT (SELECT count(*) FROM notes),
                                           (SELECT count(*) FROM sync_state WHERE key='cursor')""").fetchone()
                    self.assertEqual(actual, expected)

    def test_byte_sample(self):
        for revision in range(20):
            for id_ in range(1, 1001):
                write(self.writer, id_, f"{id_:04} / {revision:02}\n" + "x" * 1024)
        h, rows = snapshot(self.writer)
        old = self.writer.execute("SELECT sum(length(CAST(snapshot AS BLOB))) FROM changes WHERE user_id=?",
                                  (USER,)).fetchone()[0]
        new = sum(len(encoded(n).encode()) for n in rows)
        self.assertEqual((h, len(rows)), (20000, 1000))
        self.assertGreater(old, 19 * new)
        print(f"\nmodel payload: {h} entries / {old:,} B replay, {len(rows)} entries / {new:,} B snapshot",
              file=sys.stderr)


if __name__ == "__main__":
    print(f"model SQLite {sqlite3.sqlite_version}; synthetic fixtures only", flush=True)
    unittest.main(verbosity=2)
