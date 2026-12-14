package memo

import (
	"context"
	"database/sql"
	"errors"
	"strconv"
	"time"
)

// Resolve selectors against the same account and credential generation that
// the operator saw. A delayed command cannot affect a replacement session.
func (s *Server) adminChange(ctx context.Context, tx *sql.Tx, cmd string, in adminInput) (adminData, error) {
	now := s.store.now()
	ts := stamp(now)
	out := adminData{}
	var target, deviceHash string
	var err error
	var saved *instancePolicy
	switch cmd {
	case "site":
		if in.Site == nil || !in.Site.valid() || in.Site.Mode == "web" && (s.webOrigin == nil || s.cfg.WebDir == "") {
			return nil, errInput
		}
		err = savePreference(ctx, tx, cmd, in.Version, in.Site)
	case "notify":
		err = s.saveChannels(ctx, tx, in)
	case "cleanup":
		if in.Value != 0 && in.Value != 1 {
			return nil, errInput
		}
		err = savePreference(ctx, tx, cmd, in.Version, cleanupOptions{in.Value == 1})
	case "forget":
		if !uuidPattern.MatchString(in.ID) {
			return nil, errInput
		}
		target = in.ID
		err = changed(tx.ExecContext(ctx, "DELETE FROM invitations WHERE id=? AND (used_at IS NOT NULL OR revoked_at IS NOT NULL OR expires_at<=?)", target, ts))
	case "prune":
		if in.Value <= 0 {
			return nil, errInput
		}
		target, err = pruneInvites(ctx, tx, now, in.Value)
	case "settings":
		p := in.Policy
		if p == nil {
			return nil, errInput
		}
		if err = p.save(ctx, tx); err == nil {
			saved, err = loadPolicy(ctx, tx)
		}
	case "password":
		err = changed(tx.ExecContext(ctx, "UPDATE instance_admin SET password_hash=?,generation=? WHERE singleton=1", in.nextHash, uuid()))
	case "issue":
		hours := s.policy.Load().Hours
		if in.Value != 0 {
			hours = in.Value
		}
		if hours < 1 || hours > 720 {
			return nil, errInput
		}
		target = uuid()
		code := randomToken()
		until := stamp(now.Add(time.Duration(hours) * time.Hour))
		_, err = tx.ExecContext(ctx, "INSERT INTO invitations(id,code_hash,expires_at) VALUES(?,?,?)", target, hash(code), until)
		out = adminData{"id": target, "code": code, "expires": until}
	case "cancel":
		if !uuidPattern.MatchString(in.ID) {
			return nil, errInput
		}
		target = in.ID
		err = changed(tx.ExecContext(ctx, "UPDATE invitations SET revoked_at=? WHERE id=? AND used_by IS NULL AND revoked_at IS NULL AND expires_at>?", ts, target, ts))
	case "suspend", "resume", "quota":
		if !uuidPattern.MatchString(in.User) {
			return nil, errInput
		}
		target = in.User
		if _, err = tx.ExecContext(ctx, "INSERT INTO account_limits(user_id) SELECT id FROM users WHERE id=? ON CONFLICT DO NOTHING", target); err != nil {
			return nil, err
		}
		if cmd == "quota" {
			if in.Value < 0 || in.Value > 2560 {
				return nil, errInput
			}
			err = changed(tx.ExecContext(ctx, "UPDATE account_limits SET revision=revision+1,quota_mib=? WHERE user_id=? AND revision=?", in.Value, target, in.Version))
		} else {
			suspended := cmd == "suspend"
			err = changed(tx.ExecContext(ctx, "UPDATE account_limits SET revision=revision+1,suspended=? WHERE user_id=? AND revision=? AND suspended<>?", suspended, target, in.Version, suspended))
			if err == nil && suspended {
				_, err = tx.ExecContext(ctx, "UPDATE devices SET revoked_at=? WHERE user_id=? AND revoked_at IS NULL", ts, target)
			}
		}
	case "disconnect":
		if !uuidPattern.MatchString(in.ID) || !uuidPattern.MatchString(in.User) {
			return nil, errInput
		}
		target = in.ID
		err = tx.QueryRowContext(ctx, "SELECT token_hash FROM devices WHERE user_id=? AND id=? AND revoked_at IS NULL AND expires_at>?", in.User, target, ts).Scan(&deviceHash)
		if errors.Is(err, sql.ErrNoRows) {
			return nil, errConflict
		}
		if err != nil {
			return nil, err
		}
		if in.Version != s.deviceRevision(deviceHash) {
			return nil, errConflict
		}
		err = changed(tx.ExecContext(ctx, "UPDATE devices SET revoked_at=? WHERE user_id=? AND id=? AND token_hash=?", ts, in.User, target, deviceHash))
	case "revoke", "revokeAll":
		base := `UPDATE note_share_states SET version=version+1, token=NULL,created_at=NULL,expires_at=NULL,
    request_id=NULL,session_hash=NULL,request_hash=NULL WHERE epoch=? AND token IS NOT NULL AND expires_at>?`
		if cmd == "revoke" {
			if !uuidPattern.MatchString(in.User) || !uuidPattern.MatchString(in.ID) {
				return nil, errInput
			}
			target = in.User + "/" + in.ID
			err = changed(tx.ExecContext(ctx, base+" AND user_id=? AND note_id=? AND version=?", s.cfg.Epoch, ts, in.User, in.ID, in.Version))
		} else {
			p := s.policy.Load()
			if !p.SharesPaused || in.Value <= 0 || strconv.FormatInt(p.Revision, 10) != in.Version {
				return nil, errConflict
			}
			var result sql.Result
			if result, err = tx.ExecContext(ctx, base, s.cfg.Epoch, ts); err == nil {
				n, e := result.RowsAffected()
				if e != nil {
					return nil, e
				}
				if n != int64(in.Value) {
					return nil, errConflict
				}
				target = strconv.Itoa(in.Value)
			}
		}
	default:
		return nil, errInput
	}
	if err != nil {
		return nil, err
	}
	if err = audit(ctx, tx, ts, "admin", cmd, target); err != nil {
		return nil, err
	}
	if err = tx.Commit(); err != nil {
		return nil, err
	}
	if saved != nil {
		s.policy.Store(saved)
	}
	if cmd == "password" {
		clear(s.admin.sessions)
	}
	if cmd == "disconnect" {
		s.stopStreams(in.ID, deviceHash)
	}
	if cmd == "suspend" {
		s.mu.Lock()
		for id, st := range s.streams {
			if st.user == target {
				close(st.stop)
				delete(s.streams, id)
			}
		}
		s.mu.Unlock()
	}
	return out, nil
}

func (s *Server) deviceRevision(tokenHash string) string {
	return hash("device-revision:" + s.admin.salt + ":" + tokenHash)
}

// Only explicitly projected administrative metadata crosses this boundary.
// SQL column names become JSON keys. Never select a whole row from a user table.
func (s *Server) adminList(ctx context.Context, tx *sql.Tx, cmd string, in adminInput) (adminData, error) {
	if in.Offset < 0 || in.Offset > 10000000 || len(in.Query) > 256 {
		return nil, errInput
	}
	now := stamp(s.store.now())
	args := []any{in.Query}
	search := "instr(lower(u.username),lower(?))>0"
	var query string
	switch cmd {
	case "users":
		query = `SELECT u.id,u.username,u.created_at AS created,CAST(COALESCE(l.revision,0) AS TEXT) AS version,COALESCE(l.suspended,0) AS suspended,COALESCE(l.quota_mib,0) AS quota,
   (SELECT count(*) FROM devices d WHERE d.user_id=u.id AND d.revoked_at IS NULL AND d.expires_at>?) AS devices,
   (SELECT max(last_seen_at) FROM devices d WHERE d.user_id=u.id) AS seen,
   (SELECT COALESCE(sum(size),0) FROM attachment_objects o WHERE o.user_id=u.id AND o.invalid=0) AS bytes
   FROM users u LEFT JOIN account_limits l ON l.user_id=u.id WHERE ` + search + " ORDER BY u.username"
		args = []any{now, in.Query}
	case "devices":
		query = `SELECT d.id,u.id AS user,u.username,d.name,d.last_seen_at AS seen,d.expires_at AS expires,d.revoked_at AS revoked,
   d.token_hash AS binding FROM devices d JOIN users u ON d.user_id=u.id WHERE d.hidden_at IS NULL AND (` + search +
			" OR instr(lower(d.name),lower(?))>0) ORDER BY d.last_seen_at DESC,d.id"
		args = append(args, in.Query)
	case "invites", "inviteHistory":
		where := "i.used_at IS NULL AND i.revoked_at IS NULL AND i.expires_at>?"
		if cmd == "inviteHistory" {
			switch in.ID {
			case "history":
				where = "(i.used_at IS NOT NULL OR i.revoked_at IS NOT NULL OR i.expires_at<=?)"
			case "used":
				where = "i.used_at IS NOT NULL AND ? IS NOT NULL"
			case "expired":
				where = "i.used_at IS NULL AND i.revoked_at IS NULL AND i.expires_at<=?"
			case "revoked":
				where = "i.revoked_at IS NOT NULL AND ? IS NOT NULL"
			default:
				return nil, errInput
			}
		}
		query = `SELECT i.id,i.expires_at AS expires,i.revoked_at AS revoked,i.used_at AS used,u.username FROM invitations i
   LEFT JOIN users u ON u.id=i.used_by WHERE ` + where + " AND (instr(i.id,?)>0 OR " + search + ") ORDER BY i.rowid DESC"
		args = []any{now, in.Query, in.Query}
	case "shares":
		query = `SELECT u.id AS user,u.username,n.note_id AS id,CAST(n.version AS TEXT) AS version,n.created_at AS created,n.expires_at AS expires
   FROM note_share_states n JOIN users u ON n.user_id=u.id WHERE n.epoch=? AND n.token IS NOT NULL AND n.expires_at>? AND (` + search +
			" OR instr(n.note_id,?)>0) ORDER BY n.expires_at,u.id,n.note_id"
		args = []any{s.cfg.Epoch, now, in.Query, in.Query}
	case "audit":
		query = "SELECT occurred_at AS time,actor,action,target FROM admin_audit WHERE instr(action||' '||target,?)>0 ORDER BY id DESC"
	default:
		return nil, errInput
	}
	rows, err := adminRows(ctx, tx, query+" LIMIT 26 OFFSET ?", append(args, in.Offset)...)
	if err != nil {
		return nil, err
	}
	for _, row := range rows {
		if cmd == "devices" {
			binding, ok := row["binding"].(string)
			delete(row, "binding")
			if !ok {
				return nil, errConflict
			}
			row["version"] = s.deviceRevision(binding)
		}
		if cmd == "users" {
			id := row["id"].(string)
			row["images"] = s.attachments.enabled(identity{UserID: id})
			row["sharing"] = s.shares.enabled(id)
		}
	}
	return adminData{"rows": rows[:min(25, len(rows))], "more": len(rows) > 25, "now": now}, nil
}

func adminRows(ctx context.Context, tx *sql.Tx, query string, args ...any) (result []adminData, err error) {
	rows, err := tx.QueryContext(ctx, query, args...)
	if err != nil {
		return nil, err
	}
	defer finishRead(rows, &err)
	cols, err := rows.Columns()
	if err != nil {
		return nil, err
	}
	result = []adminData{}
	for rows.Next() {
		cells := make([]any, len(cols))
		dest := make([]any, len(cols))
		for i := range cells {
			dest[i] = &cells[i]
		}
		if err = rows.Scan(dest...); err != nil {
			return nil, err
		}
		row := adminData{}
		for i, c := range cols {
			row[c] = cells[i]
		}
		result = append(result, row)
	}
	return result, rows.Err()
}
