package memo

import (
	"context"
	"database/sql"
	"regexp"
	"strings"

	"github.com/yuin/goldmark"
	"github.com/yuin/goldmark/ast"
	"github.com/yuin/goldmark/extension"
	"github.com/yuin/goldmark/parser"
	"github.com/yuin/goldmark/text"
	"github.com/yuin/goldmark/util"
)

var attachmentMarkdown = newAttachmentMarkdown()
var attachmentDestination = regexp.MustCompile(`^djhx:attachment/sha256/([0-9a-f]{64})(\?[a-z0-9-]+=[A-Za-z0-9._~-]*(&[a-z0-9-]+=[A-Za-z0-9._~-]*)*)?$`)
var imageLocations = parser.NewContextKey()

type imageLocation struct {
	labelEnd int
	end      int
}

// Let Goldmark consume inline destinations and reference suffixes. Recording
// the reader position before and after that parse avoids guessing offsets.
type locatedLinks struct{ parser.InlineParser }

func (p locatedLinks) Parse(parent ast.Node, source text.Reader, pc parser.Context) ast.Node {
	_, label := source.Position()
	node := p.InlineParser.Parse(parent, source, pc)
	if image, ok := node.(*ast.Image); ok {
		_, finish := source.Position()
		pc.Get(imageLocations).(map[*ast.Image]imageLocation)[image] = imageLocation{label.Start + 1, finish.Start}
	}
	return node
}

func (p locatedLinks) CloseBlock(parent ast.Node, source text.Reader, pc parser.Context) {
	p.InlineParser.(parser.CloseBlocker).CloseBlock(parent, source, pc)
}

func newAttachmentMarkdown() goldmark.Markdown {
	inline := parser.DefaultInlineParsers()
	builtin := parser.NewLinkParser()
	for i := range inline {
		if inline[i].Value == builtin {
			inline[i].Value = locatedLinks{builtin}
		}
	}
	p := parser.NewParser(parser.WithBlockParsers(parser.DefaultBlockParsers()...),
		parser.WithInlineParsers(inline...), parser.WithParagraphTransformers(parser.DefaultParagraphTransformers()...))
	return goldmark.New(goldmark.WithParser(p), goldmark.WithExtensions(extension.Strikethrough, extension.TaskList))
}

type locatedImage struct {
	start, labelEnd, end int
	digest, title        string
}

type attachmentReferences struct {
	digests  map[string]struct{}
	images   []locatedImage
	complete bool
}

// RebuildAttachmentReferences indexes existing note revisions in bounded
// batches. Callers should use an offline epoch lock so reports describe one
// database. Budget failures are counted and leave those notes incomplete.
func (s *Store) RebuildAttachmentReferences(ctx context.Context) (indexed, incomplete int64, err error) {
	type pending struct {
		user string
		note Note
		refs attachmentReferences
	}
	var user, noteID string
	for {
		rows, err := s.db.QueryContext(ctx, `SELECT n.user_id,n.id,n.rev,n.content
FROM notes n LEFT JOIN attachment_note_index i ON n.user_id=i.user_id AND n.id=i.note_id
WHERE n.purged=0 AND (i.revision IS NULL OR i.revision<>n.rev)
AND (n.user_id,n.id)>(?,?) ORDER BY n.user_id,n.id LIMIT 16`, user, noteID)
		if err != nil {
			return indexed, incomplete, err
		}
		var batch []pending
		for rows.Next() {
			var item pending
			if err = rows.Scan(&item.user, &item.note.ID, &item.note.Rev, &item.note.Content); err != nil {
				break
			}
			batch = append(batch, item)
		}
		if err == nil {
			err = rows.Err()
		}
		finishRead(rows, &err)
		if err != nil {
			return indexed, incomplete, err
		}
		if len(batch) == 0 {
			break
		}
		for i := range batch {
			batch[i].refs = parseAttachmentReferences(batch[i].note.Content)
		}
		tx, err := s.db.BeginTx(ctx, nil)
		if err != nil {
			return indexed, incomplete, err
		}
		var done int64
		for _, item := range batch {
			var matches bool
			err = tx.QueryRowContext(ctx, "SELECT EXISTS(SELECT 1 FROM notes WHERE user_id=? AND id=? AND rev=? AND purged=0)",
				item.user, item.note.ID, item.note.Rev).Scan(&matches)
			if err != nil {
				break
			}
			if matches {
				// A repaired index cannot reconstruct continuous absence during the gap.
				if _, err = tx.ExecContext(ctx, "DELETE FROM attachment_gc_observations WHERE user_id=?", item.user); err != nil {
					break
				}
				if err = replaceAttachmentReferences(ctx, tx, item.user, item.note, item.refs); err != nil {
					break
				}
				done++
			}
		}
		if err == nil {
			err = tx.Commit()
		}
		rollbackIfOpen(tx)
		if err != nil {
			return indexed, incomplete, err
		}
		indexed += done
		tail := batch[len(batch)-1]
		user, noteID = tail.user, tail.note.ID
	}
	err = s.db.QueryRowContext(ctx, `SELECT count(*) FROM notes n
LEFT JOIN attachment_note_index i ON n.user_id=i.user_id AND n.id=i.note_id
WHERE n.purged=0 AND (i.revision IS NULL OR i.revision<>n.rev OR i.complete=0)`).Scan(&incomplete)
	return indexed, incomplete, err
}

func parseAttachmentReferences(content string) attachmentReferences {
	refs := attachmentReferences{complete: true}
	if !strings.Contains(content, "![") {
		return refs
	}
	pc := parser.NewContext()
	locations := map[*ast.Image]imageLocation{}
	pc.Set(imageLocations, locations)
	tree := attachmentMarkdown.Parser().Parse(text.NewReader([]byte(content)), parser.WithContext(pc))
	refs.digests = map[string]struct{}{}
	nodes, images := 0, 0
	_ = ast.Walk(tree, func(node ast.Node, entering bool) (ast.WalkStatus, error) {
		nodes++
		if nodes > 256*1024 {
			refs = attachmentReferences{}
			return ast.WalkStop, nil
		}
		image, ok := node.(*ast.Image)
		if !entering || !ok {
			return ast.WalkContinue, nil
		}
		normalized := util.ResolveEntityNames(util.ResolveNumericReferences(util.UnescapePunctuations(image.Destination)))
		if match := attachmentDestination.FindSubmatch(normalized); match != nil {
			images++
			if images > 2048 {
				refs = attachmentReferences{}
				return ast.WalkStop, nil
			}
			refs.digests[string(match[1])] = struct{}{}
			pos, found := locations[image]
			start := image.Pos()
			if !found || start < 0 || start+2 > pos.labelEnd || pos.labelEnd > pos.end ||
				pos.end > len(content) || content[start:start+2] != "![" || content[pos.labelEnd-1] != ']' {
				refs = attachmentReferences{}
				return ast.WalkStop, nil
			}
			title := util.ResolveEntityNames(util.ResolveNumericReferences(util.UnescapePunctuations(image.Title)))
			refs.images = append(refs.images, locatedImage{start, pos.labelEnd, pos.end, string(match[1]), string(title)})
		}
		// A nested image is part of its parent's alternative text.
		return ast.WalkSkipChildren, nil
	})
	return refs
}

func replaceAttachmentReferences(ctx context.Context, tx *sql.Tx, user string, note Note, refs attachmentReferences) error {
	if note.Purged {
		_, err := tx.ExecContext(ctx, "DELETE FROM attachment_note_index WHERE user_id=? AND note_id=?", user, note.ID)
		return err
	}
	if err := invalidateGCObservations(ctx, tx, user, note.Content, refs.complete); err != nil {
		return err
	}
	if _, err := tx.ExecContext(ctx, `INSERT INTO attachment_note_index(user_id,note_id,revision,complete)
VALUES(?,?,?,?) ON CONFLICT(user_id,note_id) DO UPDATE SET revision=excluded.revision,complete=excluded.complete`,
		user, note.ID, note.Rev, refs.complete); err != nil {
		return err
	}
	if _, err := tx.ExecContext(ctx, "DELETE FROM attachment_note_refs WHERE user_id=? AND note_id=?", user, note.ID); err != nil {
		return err
	}
	if len(refs.digests) == 0 {
		return nil
	}
	insert, err := tx.PrepareContext(ctx, "INSERT INTO attachment_note_refs(user_id,note_id,digest) VALUES(?,?,?)")
	if err != nil {
		return err
	}
	for digest := range refs.digests {
		if _, err = insert.ExecContext(ctx, user, note.ID, digest); err != nil {
			reportCleanupError(insert.Close())
			return err
		}
	}
	return insert.Close()
}
