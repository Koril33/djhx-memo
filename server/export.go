package memo

import (
	"archive/zip"
	"context"
	"database/sql"
	"encoding/json"
	"io"
	"net/http"
	"net/url"
	"os"
	"strings"
	"time"
	"unicode/utf8"
)

type manifestNote struct {
	ID       string    `json:"id"`
	File     string    `json:"file"`
	Title    string    `json:"title"`
	Deleted  bool      `json:"deleted"`
	Conflict *Conflict `json:"conflict"`
}
type manifest struct {
	FormatVersion int            `json:"format_version"`
	ExportedAt    string         `json:"exported_at"`
	SourceKind    string         `json:"source_kind"`
	Notes         []manifestNote `json:"notes"`
}

type exportSelection struct {
	deleted int
	ids     []string
	web     bool
}

func (s exportSelection) rows(ctx context.Context, tx *sql.Tx, user string) (*sql.Rows, error) {
	statement := "SELECT " + noteColumns + " FROM notes WHERE user_id=? AND purged=0"
	args := []any{user}
	if len(s.ids) != 0 {
		ids, _ := json.Marshal(s.ids)
		statement += " AND id IN (SELECT value FROM json_each(?))"
		args = append(args, string(ids))
	} else if s.deleted != -1 {
		statement += " AND deleted=?"
		args = append(args, s.deleted)
	}
	return tx.QueryContext(ctx, statement+" ORDER BY id", args...)
}

func (s exportSelection) complete(count int) bool {
	return len(s.ids) == 0 || count == len(s.ids)
}

func noteTitle(content string) string {
	for line := range strings.SplitSeq(content, "\n") {
		line = strings.TrimSpace(line)
		if line == "" {
			continue
		}
		line = strings.TrimSpace(strings.TrimLeft(line, "#"))
		if line == "" {
			return "无标题"
		}
		if utf8.RuneCountInString(line) > 80 {
			line = string([]rune(line)[:80])
		}
		return line
	}
	return "无标题"
}
func (s *Server) exportHTTP(w http.ResponseWriter, r *http.Request, a identity, web bool) {
	q, err := url.ParseQuery(r.URL.RawQuery)
	if err != nil {
		writeError(w, r, apiError("INVALID_REQUEST"))
		return
	}
	selection := exportSelection{web: web}
	mode := ""
	for k, values := range q {
		switch {
		case k == "include_deleted" && len(values) == 1 && (values[0] == "true" || values[0] == "false"):
			if values[0] == "true" {
				selection.deleted = -1
			}
		case k == "attachments" && len(values) == 1 && (values[0] == "complete" || values[0] == "text"):
			mode = values[0]
		default:
			writeError(w, r, apiError("INVALID_REQUEST"))
			return
		}
	}
	s.exportNotes(w, r, a, selection, mode)
}

func (s *Server) exportNotes(w http.ResponseWriter, r *http.Request, a identity, selection exportSelection, mode string) {
	if mode != "" {
		if err := s.exportAttachments(w, r, a, selection, mode == "text"); err != nil {
			writeError(w, r, err)
		}
		return
	}
	if err := s.exportText(w, r, a, selection); err != nil {
		writeError(w, r, err)
	}
}

func (s *Server) exportText(w http.ResponseWriter, r *http.Request, a identity, selection exportSelection) error {
	ctx := r.Context()
	db := s.store.db
	if selection.web {
		select {
		case s.webQueries <- struct{}{}:
			defer func() { <-s.webQueries }()
		default:
			w.Header().Set("Retry-After", "1")
			return apiError("SERVER_BUSY")
		}
		var cancel context.CancelFunc
		ctx, cancel = context.WithTimeout(ctx, 15*time.Second)
		defer cancel()
		var err error
		db, err = sql.Open("sqlite", s.store.readDSN)
		if err != nil {
			return err
		}
		defer func() { reportCleanupError(db.Close()) }()
	}
	f, e := os.CreateTemp("", "djhx-export-*.zip")
	if e != nil {
		return e
	}
	defer func() {
		reportCleanupError(f.Close())
		reportCleanupError(os.Remove(f.Name()))
	}()
	tx, e := db.BeginTx(ctx, &sql.TxOptions{ReadOnly: true})
	if e != nil {
		return e
	}
	defer rollbackIfOpen(tx)
	rows, e := selection.rows(ctx, tx, a.UserID)
	if e != nil {
		return e
	}
	zw := zip.NewWriter(f)
	m := manifest{1, stamp(s.store.now()), "server", []manifestNote{}}
	textBytes := 0
	for rows.Next() {
		n, err := scanNote(rows)
		if err != nil {
			e = err
			break
		}
		textBytes += len(n.Content)
		if selection.web && (textBytes > attachmentExportTextLimit || len(m.Notes) == 25_000) {
			e = apiError("PAYLOAD_TOO_LARGE")
			break
		}
		var entry io.Writer
		entry, err = zw.Create(n.ID + ".md")
		if err != nil {
			e = err
			break
		}
		if _, err = io.WriteString(entry, n.Content); err != nil {
			e = err
			break
		}
		m.Notes = append(m.Notes, manifestNote{n.ID, n.ID + ".md", noteTitle(n.Content), n.Deleted, n.Conflict})
	}
	if e == nil {
		e = rows.Err()
	}
	finishRead(rows, &e)
	if e == nil && !selection.complete(len(m.Notes)) {
		e = apiError("NOT_FOUND")
	}
	if e == nil {
		e = tx.Commit()
	}
	if e != nil {
		reportCleanupError(zw.Close())
		return e
	}
	entry, e := zw.Create("manifest.json")
	if e == nil {
		e = json.NewEncoder(entry).Encode(m)
	}
	if e == nil {
		e = zw.Close()
	} else {
		reportCleanupError(zw.Close())
	}
	if e == nil {
		e = f.Sync()
	}
	if e == nil {
		_, e = f.Seek(0, io.SeekStart)
	}
	if e != nil {
		return e
	}
	if selection.web {
		if e := validIdentity(ctx, s.store.db, a, stamp(s.store.now())); e != nil {
			return e
		}
	}
	return writeExport(w, f)
}

func writeExport(w http.ResponseWriter, f *os.File) error {
	stat, e := f.Stat()
	if e != nil {
		return e
	}
	// Bound the send separately from the database work; a slow client must not
	// hold the export file or the query slot indefinitely.
	if ctl := http.NewResponseController(w); ctl != nil {
		_ = ctl.SetWriteDeadline(time.Now().Add(75 * time.Second))
	}
	w.Header().Set("Content-Type", "application/zip")
	w.Header().Set("Content-Disposition", `attachment; filename="djhx-memo-export.zip"`)
	w.Header().Set("Content-Length", num(stat.Size()))
	w.WriteHeader(200)
	_, _ = io.Copy(w, f)
	return nil
}
