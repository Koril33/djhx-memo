package memo

import (
	"context"
	"crypto/rand"
	"database/sql"
	"encoding/json"
	"errors"
	"math"
	"time"
)

const shareLimit = 1000
const shareLifetime = 604800

type shareState struct {
	NoteID  string      `json:"note_id"`
	NoteRev string      `json:"note_rev"`
	Version string      `json:"version"`
	Share   *shareGrant `json:"share"`
}

type shareGrant struct {
	URL       string `json:"url"`
	CreatedAt string `json:"created_at"`
	ExpiresAt string `json:"expires_at"`
}

type shareRecord struct {
	version                             int64
	token, created, expires             sql.NullString
	requestID, sessionHash, requestHash sql.NullString
}

type shareWrite struct {
	Action  string `json:"action"`
	ID      string `json:"request_id"`
	Version string `json:"expected_version"`
	NoteRev string `json:"expected_note_rev,omitempty"`
	TTL     int    `json:"expires_in,omitempty"`
}

func (r shareRecord) active(now string) bool { return r.token.Valid && r.expires.String > now }
func (r shareRecord) state(id, rev, base, now string) shareState {
	state := shareState{NoteID: id, NoteRev: rev, Version: num(r.version)}
	if r.active(now) {
		state.Share = &shareGrant{URL: base + "/s/" + r.token.String, CreatedAt: r.created.String, ExpiresAt: r.expires.String}
	}
	return state
}

func shareNote(ctx context.Context, q querier, user, id string) (string, error) {
	var rev int64
	var deleted, purged bool
	err := q.QueryRowContext(ctx, "SELECT rev,deleted,purged FROM notes WHERE user_id=? AND id=?", user, id).Scan(&rev, &deleted, &purged)
	switch {
	case errors.Is(err, sql.ErrNoRows):
		return "", apiError("NOT_FOUND")
	case err != nil:
		return "", err
	case deleted || purged:
		return "", apiError("SHARE_NOTE_UNAVAILABLE")
	default:
		return num(rev), nil
	}
}

func loadShare(ctx context.Context, q querier, user, note, epoch string) (r shareRecord, err error) {
	err = q.QueryRowContext(ctx, `SELECT version,token,created_at,expires_at,request_id,session_hash,request_hash
        FROM note_share_states WHERE user_id=? AND note_id=? AND epoch=?`, user, note, epoch).
		Scan(&r.version, &r.token, &r.created, &r.expires, &r.requestID, &r.sessionHash, &r.requestHash)
	if errors.Is(err, sql.ErrNoRows) {
		err = nil
	}
	return
}

func (s *Store) shareRead(ctx context.Context, a identity, id, epoch, base string) (shareState, error) {
	tx, err := s.db.BeginTx(ctx, &sql.TxOptions{ReadOnly: true})
	if err != nil {
		return shareState{}, err
	}
	defer func() { _ = tx.Rollback() }()
	now := stamp(s.now())
	if err = validIdentity(ctx, tx, a, now); err != nil {
		return shareState{}, err
	}
	rev, err := shareNote(ctx, tx, a.UserID, id)
	if err != nil {
		return shareState{}, err
	}
	record, err := loadShare(ctx, tx, a.UserID, id, epoch)
	if err != nil {
		return shareState{}, err
	}
	return record.state(id, rev, base, now), tx.Commit()
}

func (s *Store) shareList(ctx context.Context, a identity, epoch, base string) ([]shareState, error) {
	tx, err := s.db.BeginTx(ctx, &sql.TxOptions{ReadOnly: true})
	if err != nil {
		return nil, err
	}
	defer func() { _ = tx.Rollback() }()
	now := stamp(s.now())
	if err = validIdentity(ctx, tx, a, now); err != nil {
		return nil, err
	}
	rows, err := tx.QueryContext(ctx, `SELECT n.id,n.rev,s.version,s.token,s.created_at,s.expires_at
        FROM note_share_states s JOIN notes n ON n.user_id=s.user_id AND n.id=s.note_id
        WHERE s.user_id=? AND s.epoch=? AND s.token IS NOT NULL AND s.expires_at>? AND n.deleted=0 AND n.purged=0
        ORDER BY n.id LIMIT ?`, a.UserID, epoch, now, shareLimit)
	if err != nil {
		return nil, err
	}
	defer func() { _ = rows.Close() }()
	out := make([]shareState, 0)
	for rows.Next() {
		var id string
		var rev int64
		var r shareRecord
		if err = rows.Scan(&id, &rev, &r.version, &r.token, &r.created, &r.expires); err != nil {
			return nil, err
		}
		out = append(out, r.state(id, num(rev), base, now))
	}
	if err = rows.Err(); err != nil {
		return nil, err
	}
	return out, tx.Commit()
}

func (s *Store) shareApply(ctx context.Context, a identity, id, epoch, base string, op shareWrite) (shareState, error) {
	tx, err := s.db.BeginTx(ctx, nil)
	if err != nil {
		return shareState{}, err
	}
	defer func() { _ = tx.Rollback() }()
	now := s.now()
	ts := stamp(now)
	var paused bool
	if err = tx.QueryRowContext(ctx, "SELECT shares_paused FROM instance_policy WHERE singleton=1").Scan(&paused); err != nil {
		return shareState{}, err
	}
	if paused && op.Action != "revoke" {
		return shareState{}, apiError("NOT_FOUND")
	}
	if err = validIdentity(ctx, tx, a, ts); err != nil {
		return shareState{}, err
	}
	rev, err := shareNote(ctx, tx, a.UserID, id)
	if err != nil {
		return shareState{}, err
	}
	record, err := loadShare(ctx, tx, a.UserID, id, epoch)
	if err != nil {
		return shareState{}, err
	}

	encoded, _ := json.Marshal(op)
	fingerprint := hash(string(encoded))
	session := hash("share-receipt:" + a.DeviceID + ":" + a.TokenHash)
	active := record.active(ts)
	conflict := apiError("SHARE_STATE_CHANGED")
	if record.requestID.String == op.ID && record.sessionHash.String == session {
		if record.requestHash.String != fingerprint || active == (op.Action == "revoke") {
			return shareState{}, conflict
		}
		return record.state(id, rev, base, ts), tx.Commit()
	}
	if op.Version != num(record.version) {
		return shareState{}, conflict
	}
	if op.Action != "revoke" {
		if rev != op.NoteRev || active != (op.Action == "rotate") || record.version >= math.MaxInt64-1 {
			return shareState{}, conflict
		}
		if !active {
			var count int
			err = tx.QueryRowContext(ctx, `SELECT count(*) FROM note_share_states
                WHERE user_id=? AND epoch=? AND token IS NOT NULL AND expires_at>?`, a.UserID, epoch, ts).Scan(&count)
			if err != nil {
				return shareState{}, err
			}
			if count >= shareLimit {
				return shareState{}, apiError("SHARE_LIMIT_REACHED")
			}
		}
		token, err := issueShareToken(ctx, tx)
		if err != nil {
			return shareState{}, err
		}
		record.token = sql.NullString{String: token, Valid: true}
		record.created = sql.NullString{String: ts, Valid: true}
		record.expires = sql.NullString{String: stamp(now.Add(time.Duration(op.TTL) * time.Second)), Valid: true}
	} else {
		record.token, record.created, record.expires = sql.NullString{}, sql.NullString{}, sql.NullString{}
	}
	if record.version < math.MaxInt64 {
		record.version++
	}
	_, err = tx.ExecContext(ctx, `INSERT INTO note_share_states
        (user_id,note_id,epoch,version,token,created_at,expires_at,request_id,session_hash,request_hash,image_grant)
        VALUES (?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(user_id,note_id) DO UPDATE SET
        epoch=excluded.epoch, version=excluded.version, token=excluded.token,
        created_at=excluded.created_at, expires_at=excluded.expires_at, request_id=excluded.request_id,
        session_hash=excluded.session_hash, request_hash=excluded.request_hash, image_grant=excluded.image_grant`,
		a.UserID, id, epoch, record.version, record.token, record.created, record.expires, op.ID, session, fingerprint, record.token.Valid)
	if err != nil {
		return shareState{}, err
	}
	if s.failpoint != nil {
		if err = s.failpoint("share_before_commit"); err != nil {
			return shareState{}, err
		}
	}
	return record.state(id, rev, base, ts), tx.Commit()
}

func issueShareToken(ctx context.Context, tx *sql.Tx) (string, error) {
	const alphabet = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz"
	for range 5 {
		var token [12]byte
		var sample [1]byte
		for i := 0; i < len(token); {
			if _, err := rand.Read(sample[:]); err != nil {
				return "", err
			}
			if sample[0] < 248 {
				token[i] = alphabet[sample[0]%62]
				i++
			}
		}
		value := string(token[:])
		result, err := tx.ExecContext(ctx, "INSERT INTO issued_share_tokens VALUES (?) ON CONFLICT(digest) DO NOTHING", hash(value))
		if err != nil {
			return "", err
		}
		if count, err := result.RowsAffected(); err != nil || count == 1 {
			return value, err
		}
	}
	return "", apiError("SERVER_BUSY")
}

// AdminShares counts active grants or revokes selected grants without exposing the URL.
// Passing no selectors targets all accounts. A note selector requires a user selector.
func (s *Store) AdminShares(ctx context.Context, epoch, user, note string, revoke bool) (int64, error) {
	if !uuidPattern.MatchString(epoch) || user != "" && !uuidPattern.MatchString(user) ||
		note != "" && (user == "" || !uuidPattern.MatchString(note)) {
		return 0, apiError("INVALID_REQUEST")
	}
	where := " WHERE epoch=? AND token IS NOT NULL"
	args := []any{epoch}
	if user != "" {
		where += " AND user_id=?"
		args = append(args, user)
	}
	if note != "" {
		where += " AND note_id=?"
		args = append(args, note)
	}
	if !revoke {
		var count int64
		err := s.db.QueryRowContext(ctx, "SELECT count(*) FROM note_share_states"+where+" AND expires_at>?", append(args, stamp(s.now()))...).Scan(&count)
		return count, err
	}
	result, err := s.db.ExecContext(ctx, `UPDATE note_share_states
        SET version=version+1,token=NULL,created_at=NULL,expires_at=NULL,
        request_id=NULL,session_hash=NULL,request_hash=NULL`+where, args...)
	if err != nil {
		return 0, err
	}
	return result.RowsAffected()
}

// CleanShares clears inactive credentials in a bounded batch while preserving replay fences and issued digests.
func (s *Store) CleanShares(ctx context.Context, epoch string) (int64, error) {
	if !uuidPattern.MatchString(epoch) {
		return 0, apiError("INVALID_REQUEST")
	}
	result, err := s.db.ExecContext(ctx, `UPDATE note_share_states
        SET token=NULL,created_at=NULL,expires_at=NULL,request_id=NULL,session_hash=NULL,request_hash=NULL
        WHERE rowid IN (SELECT rowid FROM note_share_states
          WHERE token IS NOT NULL AND (epoch<>? OR expires_at<=?) LIMIT 256)`, epoch, stamp(s.now()))
	if err != nil {
		return 0, err
	}
	return result.RowsAffected()
}
