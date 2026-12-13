package memo

import (
	"archive/zip"
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"os"
	"slices"
	"strings"
	"time"
)

const attachmentExportLimit = 128 << 20
const attachmentExportTextLimit = 32 << 20

type attachmentExportNote struct {
	note Note
	refs []locatedImage
}

type attachmentExportSnapshot struct {
	notes []attachmentExportNote
	files map[string][]string
	meta  map[string]attachmentObject
}

type attachmentReport struct {
	Digest    string   `json:"digest"`
	NoteFiles []string `json:"note_files"`
}

type attachmentExportEntry struct {
	Digest string `json:"digest"`
	File   string `json:"file"`
	Mime   string `json:"mime"`
	Size   int64  `json:"size"`
}

type attachmentExportManifest struct {
	manifest
	Objects []attachmentExportEntry `json:"attachments"`
	Missing []attachmentReport      `json:"missing_attachments"`
	Omitted []attachmentReport      `json:"omitted_attachments"`
}

func (s *Server) exportAttachments(w http.ResponseWriter, r *http.Request, owner identity, selection exportSelection, textOnly bool) error {
	a := s.attachments
	if !a.enabled(owner) {
		return apiError("NOT_FOUND")
	}
	if r.URL.EscapedPath() != r.URL.Path {
		return apiError("INVALID_REQUEST")
	}
	if err := s.validateAttachmentHeaders(r); err != nil {
		return err
	}
	if !a.slot(owner.UserID) {
		w.Header().Set("Retry-After", "1")
		return apiError("RATE_LIMITED")
	}
	defer a.releaseSlot(owner.UserID)
	if err := http.NewResponseController(w).SetWriteDeadline(time.Now().Add(75 * time.Second)); err != nil {
		return apiError("SERVER_BUSY")
	}
	ctx, cancel := context.WithTimeout(r.Context(), 60*time.Second)
	defer cancel()
	snapshot, err := s.attachmentExportSnapshot(ctx, owner, selection)
	if err != nil {
		return err
	}
	f, err := os.CreateTemp("", "djhx-attachment-export-*.zip")
	if err != nil {
		return err
	}
	defer func() {
		reportCleanupError(f.Close())
		reportCleanupError(os.Remove(f.Name()))
	}()
	if err = a.packAttachments(ctx, f, snapshot, textOnly, stamp(s.store.now())); err != nil {
		return err
	}
	if _, err = f.Seek(0, io.SeekStart); err != nil {
		return err
	}
	if err = validIdentity(ctx, s.store.db, owner, stamp(s.store.now())); err != nil {
		return err
	}
	if !a.enabled(owner) {
		return apiError("NOT_FOUND")
	}
	w.Header().Set(attachmentEpochHeader, s.cfg.Epoch)
	return writeExport(w, f)
}

func (s *Server) attachmentExportSnapshot(ctx context.Context, owner identity, selection exportSelection) (out attachmentExportSnapshot, err error) {
	out = attachmentExportSnapshot{files: map[string][]string{}, meta: map[string]attachmentObject{}}
	// Keep the bounded export snapshot on a separate WAL reader so Markdown
	// processing cannot hold the service connection used by sync and auth.
	reader, err := sql.Open("sqlite", s.store.readDSN)
	if err != nil {
		return out, err
	}
	defer finishRead(reader, &err)
	tx, err := reader.BeginTx(ctx, &sql.TxOptions{ReadOnly: true})
	if err != nil {
		return out, err
	}
	defer rollbackIfOpen(tx)
	if err = validIdentity(ctx, tx, owner, stamp(s.store.now())); err != nil {
		return out, err
	}
	rows, err := selection.rows(ctx, tx, owner.UserID)
	if err != nil {
		return out, err
	}
	defer finishRead(rows, &err)
	textBytes := 0
	for rows.Next() {
		if err := ctx.Err(); err != nil {
			return out, err
		}
		note, err := scanNote(rows)
		if err != nil {
			return out, err
		}
		textBytes += len(note.Content)
		if textBytes > attachmentExportTextLimit || len(out.notes) == 25_000 {
			return out, apiError("PAYLOAD_TOO_LARGE")
		}
		if !uuidPattern.MatchString(note.ID) {
			return out, apiError("SERVER_BUSY")
		}
		refs := parseAttachmentReferences(note.Content)
		if !refs.complete {
			return out, apiError("SERVER_BUSY")
		}
		for digest := range refs.digests {
			out.files[digest] = append(out.files[digest], note.ID+".md")
		}
		if len(out.files) > 25_000 {
			return out, apiError("PAYLOAD_TOO_LARGE")
		}
		out.notes = append(out.notes, attachmentExportNote{note, refs.images})
	}
	if err = rows.Err(); err != nil {
		return out, err
	}
	if err = rows.Close(); err != nil {
		return out, err
	}
	if !selection.complete(len(out.notes)) {
		return out, apiError("NOT_FOUND")
	}
	if len(out.files) != 0 {
		digests := make([]string, 0, len(out.files))
		for digest := range out.files {
			digests = append(digests, digest)
		}
		wanted, marshalErr := json.Marshal(digests)
		if marshalErr != nil {
			return out, marshalErr
		}
		objects, queryErr := tx.QueryContext(ctx, `SELECT a.digest,a.generation,a.mime,a.size,a.width,a.height
			FROM json_each(?) wanted JOIN attachment_objects a ON a.user_id=? AND a.digest=wanted.value
			WHERE a.invalid=0`, string(wanted), owner.UserID)
		if queryErr != nil {
			return out, queryErr
		}
		defer finishRead(objects, &err)
		for objects.Next() {
			var meta attachmentObject
			if err := objects.Scan(&meta.Digest, &meta.gen, &meta.MIME, &meta.Size, &meta.Width, &meta.Height); err != nil {
				return out, err
			}
			out.meta[meta.Digest] = meta
		}
		if err := objects.Err(); err != nil {
			return out, err
		}
		if err := objects.Close(); err != nil {
			return out, err
		}
	}
	// The root holds only immutable generations; GC does not run. No set of
	// open file descriptors has to be held across the ZIP write.
	return out, tx.Commit()
}

func (a *attachmentLab) packAttachments(ctx context.Context, output io.Writer, snapshot attachmentExportSnapshot, textOnly bool, now string) error {
	m := attachmentExportManifest{manifest: manifest{1, now, "server", []manifestNote{}},
		Objects: []attachmentExportEntry{}, Missing: []attachmentReport{}, Omitted: []attachmentReport{}}
	archive := zip.NewWriter(output)
	destinations := map[string]string{}
	digests := make([]string, 0, len(snapshot.files))
	for digest := range snapshot.files {
		digests = append(digests, digest)
	}
	slices.Sort(digests)
	remaining := int64(attachmentExportLimit)
	for _, digest := range digests {
		if err := ctx.Err(); err != nil {
			return apiError("SERVER_BUSY")
		}
		report := attachmentReport{"sha256:" + digest, snapshot.files[digest]}
		meta, exists := snapshot.meta[digest]
		if !exists {
			m.Missing = append(m.Missing, report)
			continue
		}
		if meta.Size > remaining {
			if !textOnly {
				return apiError("PAYLOAD_TOO_LARGE")
			}
			m.Omitted = append(m.Omitted, report)
			continue
		}
		remaining -= meta.Size
		raw, err := a.check(meta)
		if errors.Is(err, errAttachmentUnavailable) {
			m.Missing = append(m.Missing, report)
			continue
		}
		if err != nil {
			return apiError("SERVER_BUSY")
		}
		if textOnly {
			m.Omitted = append(m.Omitted, report)
			continue
		}
		ext := "png"
		if meta.MIME == "image/jpeg" {
			ext = "jpg"
		}
		path := "attachments/" + digest + "." + ext
		entry, err := archive.CreateHeader(&zip.FileHeader{Name: path, Method: zip.Store})
		if err != nil {
			return err
		}
		if _, err = entry.Write(raw); err != nil {
			return err
		}
		destinations[digest] = path
		m.Objects = append(m.Objects, attachmentExportEntry{report.Digest, path, meta.MIME, meta.Size})
	}
	if !textOnly && len(m.Missing) != 0 {
		return apiError("ATTACHMENT_EXPORT_INCOMPLETE")
	}
	for _, item := range snapshot.notes {
		if ctx.Err() != nil {
			return apiError("SERVER_BUSY")
		}
		note := item.note
		path := note.ID + ".md"
		entry, err := archive.Create(path)
		if err != nil {
			return err
		}
		if err = rewriteAttachmentMarkdown(entry, note.Content, item.refs, destinations); err != nil {
			return err
		}
		m.Notes = append(m.Notes, manifestNote{note.ID, path, noteTitle(note.Content), note.Deleted, note.Conflict})
	}
	entry, err := archive.Create("manifest.json")
	if err != nil {
		return err
	}
	if len(digests) == 0 {
		err = json.NewEncoder(entry).Encode(m.manifest)
	} else {
		m.FormatVersion = 2
		err = json.NewEncoder(entry).Encode(m)
	}
	if err != nil {
		return err
	}
	return archive.Close()
}

var escapeExportTitle = strings.NewReplacer("\\", "\\\\", "\"", "\\\"", "\r", " ", "\n", " ")

func rewriteAttachmentMarkdown(out io.Writer, source string, images []locatedImage, destinations map[string]string) error {
	var b strings.Builder
	cursor := 0
	for _, image := range images {
		target, exists := destinations[image.digest]
		if !exists {
			continue
		}
		if image.start < cursor || image.labelEnd > image.end || image.end > len(source) {
			return apiError("SERVER_BUSY")
		}
		b.WriteString(source[cursor:image.labelEnd])
		b.WriteByte('(')
		b.WriteString(target)
		if image.title != "" {
			b.WriteString(" \"")
			b.WriteString(escapeExportTitle.Replace(image.title))
			b.WriteByte('"')
		}
		b.WriteByte(')')
		cursor = image.end
	}
	b.WriteString(source[cursor:])
	_, err := io.WriteString(out, b.String())
	return err
}
