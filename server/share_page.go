package memo

import (
	"bytes"
	"crypto/sha256"
	"encoding/base64"
	"errors"
	"html/template"
	"io"
	"net/url"
	"regexp"
	"strconv"
	"strings"

	"github.com/yuin/goldmark"
	"github.com/yuin/goldmark/ast"
	"github.com/yuin/goldmark/extension"
	"github.com/yuin/goldmark/renderer"
	"github.com/yuin/goldmark/util"
	"golang.org/x/net/html"
)

const shareCSS = `html{color-scheme:light dark;font:100%/1.65 system-ui,sans-serif}body{max-width:48rem;margin:2rem auto;padding:0 1.25rem;overflow-wrap:anywhere}pre{overflow:auto;background:color-mix(in srgb,Canvas 90%,CanvasText);padding:1em}footer{margin-top:2rem;border-top:1px solid GrayText;padding-top:1rem}img{max-width:100%;height:auto}table{border-collapse:collapse}td,th{border:1px solid GrayText;padding:.3rem .6rem}`
const shareOutputLimit = 8 << 20
const shareMarkdownMarkers = 64 << 10

var privateShareAttachment = regexp.MustCompile(`(?i)djhx:attachment/sha256/[0-9a-f]{64}(\?[a-z0-9-]+=[a-z0-9._~-]*(&[a-z0-9-]+=[a-z0-9._~-]*)*)?`)

func redactShareAttachments(source string) string {
	return privateShareAttachment.ReplaceAllString(source, "[…]")
}

var shareCSP = func() string {
	digest := sha256.Sum256([]byte(shareCSS))
	return "default-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; img-src 'self'; style-src 'sha256-" +
		base64.StdEncoding.EncodeToString(digest[:]) + "'"
}()

var shareTemplate = template.Must(template.New("share").Parse(`<!doctype html>
<html lang="{{.Lang}}"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>{{.Title}}</title><style>` + shareCSS + `</style>
<main>{{.Body}}</main><footer>{{.Footer}}</footer></html>`))

var shareMarkdown = goldmark.New(
	goldmark.WithExtensions(extension.Table, extension.Strikethrough, extension.TaskList, extension.Linkify),
	goldmark.WithRendererOptions(renderer.WithNodeRenderers(util.Prioritized(escapedMarkdownHTML{}, 50))),
)

type escapedMarkdownHTML struct{}

func (escapedMarkdownHTML) RegisterFuncs(reg renderer.NodeRendererFuncRegisterer) {
	reg.Register(ast.KindHTMLBlock, escapedHTMLNode)
	reg.Register(ast.KindRawHTML, escapedHTMLNode)
}

func escapedHTMLNode(w util.BufWriter, source []byte, node ast.Node, entering bool) (ast.WalkStatus, error) {
	if !entering {
		return ast.WalkContinue, nil
	}
	switch raw := node.(type) {
	case *ast.RawHTML:
		for i := range raw.Segments.Len() {
			segment := raw.Segments.At(i)
			template.HTMLEscape(w, segment.Value(source))
		}
	case *ast.HTMLBlock:
		for i := range raw.Lines().Len() {
			line := raw.Lines().At(i)
			template.HTMLEscape(w, line.Value(source))
		}
		if raw.HasClosure() {
			line := raw.ClosureLine
			template.HTMLEscape(w, line.Value(source))
		}
	}
	return ast.WalkSkipChildren, nil
}

type shareOutput struct {
	bytes.Buffer
	exceeded bool
}

func (b *shareOutput) Write(data []byte) (int, error) {
	if b.Len()+len(data) > shareOutputLimit || b.exceeded {
		b.exceeded = true
		return 0, errors.New("share output limit")
	}
	return b.Buffer.Write(data)
}

func publicPageLanguage(header string) string {
	best := -1.0
	lang := "en"
	for item := range strings.SplitSeq(header, ",") {
		parts := strings.SplitN(strings.TrimSpace(item), ";", 2)
		tag := strings.ToLower(strings.TrimSpace(parts[0]))
		tag, _, _ = strings.Cut(tag, "-")
		if tag != "zh" && tag != "en" {
			continue
		}
		q := 1.0
		if len(parts) == 2 {
			value, valid := strings.CutPrefix(strings.TrimSpace(parts[1]), "q=")
			parsed, err := strconv.ParseFloat(value, 64)
			if !valid || err != nil || !(parsed > 0 && parsed <= 1) {
				continue
			}
			q = parsed
		}
		if q > best {
			best = q
			if tag == "zh" {
				lang = "zh-CN"
			} else {
				lang = "en"
			}
		}
	}
	return lang
}

func publicSharePage(source, lang string, imageSets ...map[string]string) []byte {
	if len(source) > maxContent {
		return nil
	}
	var body template.HTML
	var title string
	if shareComplexityExceeded(source) {
		title = "Untitled"
		message := "This note is too complex to preview."
		if lang == "zh-CN" {
			title = "无标题"
			message = "这条笔记的正文结构超出了预览上限。"
		}
		body = template.HTML("<p>" + template.HTMLEscapeString(message) + "</p>")
	} else {
		allowed := map[string]bool{}
		if len(imageSets) == 1 && len(imageSets[0]) > 0 {
			source, allowed = rewriteShareImages(source, imageSets[0])
		}
		var raw shareOutput
		if shareMarkdown.Convert([]byte(source), &raw) != nil || raw.exceeded {
			return nil
		}
		safe, err := safeShareHTML(&raw.Buffer, allowed, lang)
		if err != nil {
			return nil
		}
		body = safe
		title = shareBodyTitle(safe)
	}
	footer := "Shared by a user. The content does not represent DJHX Memo."
	if lang == "zh-CN" {
		footer = "这是一条用户分享的笔记，内容不代表 DJHX Memo。"
	} else if title == "无标题" {
		title = "Untitled"
	}
	var page shareOutput
	if err := shareTemplate.Execute(&page, struct {
		Lang, Title, Footer string
		Body                template.HTML
	}{lang, title, footer, body}); err != nil || page.exceeded {
		return nil
	}
	return page.Bytes()
}

func shareBodyTitle(body template.HTML) string {
	tokens := html.NewTokenizer(strings.NewReader(string(body)))
	var line strings.Builder
	for {
		switch tokens.Next() {
		case html.ErrorToken:
			return noteTitle(line.String())
		case html.TextToken:
			line.Write(tokens.Text())
		case html.StartTagToken, html.EndTagToken, html.SelfClosingTagToken:
			tag, _ := tokens.TagName()
			switch string(tag) {
			case "br", "p", "pre", "li", "h1", "h2", "h3", "h4", "h5", "h6", "td", "th":
				if strings.TrimSpace(line.String()) != "" {
					return noteTitle(line.String())
				}
				line.Reset()
			}
		}
	}
}

func shareComplexityExceeded(source string) bool {
	markers := 0
	for i := range len(source) {
		switch source[i] {
		case '\n', '\r', '\t', '*', '_', '~', '`', '[', ']', '<', '>', '!', '#', '-', '+', '|', '\\':
			markers++
			if markers > shareMarkdownMarkers {
				return true
			}
		}
	}
	return false
}

// safeShareHTML emits markup from fixed tag and attribute names. Text and attribute
// values are always re-escaped and no original HTML token is copied to the response.
func safeShareHTML(src io.Reader, allowed map[string]bool, lang string) (template.HTML, error) {
	tokens := html.NewTokenizer(src)
	tokens.SetMaxBuf(shareOutputLimit)
	var out shareOutput
	for {
		switch tokens.Next() {
		case html.ErrorToken:
			if tokens.Err() != io.EOF {
				return "", tokens.Err()
			}
			return template.HTML(out.String()), nil
		case html.TextToken:
			template.HTMLEscape(&out, []byte(redactShareAttachments(string(tokens.Text()))))
		case html.StartTagToken, html.SelfClosingTagToken:
			tag := tokens.Token()
			switch tag.Data {
			case "p", "pre", "code", "blockquote", "em", "strong", "del", "ul", "li", "h1", "h2", "h3", "h4", "h5", "h6", "table", "thead", "tbody", "tr", "th", "td", "hr", "br":
				_, _ = out.Write([]byte("<" + tag.Data + ">"))
			case "ol":
				_, _ = out.Write([]byte("<ol"))
				if start, err := strconv.ParseUint(htmlAttr(tag, "start"), 10, 32); err == nil {
					_, _ = out.Write([]byte(` start="` + strconv.FormatUint(start, 10) + `"`))
				}
				_, _ = out.Write([]byte(">"))
			case "a":
				href := htmlAttr(tag, "href")
				_, _ = out.Write([]byte("<a"))
				if target, err := url.Parse(href); err == nil && !privateShareAttachment.MatchString(href) &&
					target.User == nil && target.Hostname() != "" &&
					(target.Scheme == "http" || target.Scheme == "https") {
					_, _ = out.Write([]byte(` href="`))
					template.HTMLEscape(&out, []byte(target.String()))
					_, _ = out.Write([]byte(`" rel="noopener noreferrer nofollow"`))
				}
				_, _ = out.Write([]byte(">"))
			case "img":
				alt := []byte(redactShareAttachments(htmlAttr(tag, "alt")))
				if len(alt) == 0 {
					alt = []byte("[Image unavailable]")
					if lang == "zh-CN" {
						alt = []byte("[图片不可用]")
					}
				}
				path := htmlAttr(tag, "src")
				if allowed[path] {
					_, _ = out.Write([]byte(`<img loading="lazy" src="`))
					template.HTMLEscape(&out, []byte(path))
					_, _ = out.Write([]byte(`" alt="`))
					template.HTMLEscape(&out, alt)
					_, _ = out.Write([]byte(`">`))
				} else {
					template.HTMLEscape(&out, alt)
				}
			case "input":
				if htmlAttr(tag, "type") == "checkbox" {
					_, _ = out.Write([]byte(`<input type="checkbox" disabled`))
					for _, attr := range tag.Attr {
						if attr.Key == "checked" {
							_, _ = out.Write([]byte(" checked"))
							break
						}
					}
					_, _ = out.Write([]byte(">"))
				}
			}
		case html.EndTagToken:
			name, _ := tokens.TagName()
			switch string(name) {
			case "p", "pre", "code", "blockquote", "em", "strong", "del", "ul", "ol", "li", "h1", "h2", "h3", "h4", "h5", "h6", "table", "thead", "tbody", "tr", "th", "td", "a":
				_, _ = out.Write([]byte("</" + string(name) + ">"))
			}
		}
		if out.exceeded {
			return "", errors.New("share output limit")
		}
	}
}

func htmlAttr(tag html.Token, name string) string {
	for _, attr := range tag.Attr {
		if attr.Key == name {
			return attr.Val
		}
	}
	return ""
}

func publicErrorPage(lang string, code int) []byte {
	title := "Note unavailable"
	if lang == "zh-CN" {
		title = "笔记无法访问"
	}
	if code == 429 || code == 503 {
		title = "Please try again later"
		if lang == "zh-CN" {
			title = "请稍后重试"
		}
	}
	return []byte(`<!doctype html><html lang="` + lang + `"><meta charset="utf-8"><title>` + title +
		"</title><main><h1>" + title + "</h1></main></html>")
}
