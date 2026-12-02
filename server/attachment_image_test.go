package memo

import (
	"bytes"
	"crypto/sha256"
	"encoding/binary"
	"encoding/json"
	"fmt"
	"hash/crc32"
	"image"
	"image/color"
	"image/jpeg"
	"image/png"
	"os"
	"testing"
)

func attachmentExamples(t *testing.T) ([]byte, []byte) {
	t.Helper()
	img := image.NewNRGBA(image.Rect(0, 0, 2, 3))
	img.SetNRGBA(0, 0, color.NRGBA{R: 255, A: 127})
	var p, j bytes.Buffer
	if err := png.Encode(&p, img); err != nil {
		t.Fatal(err)
	}
	if err := jpeg.Encode(&j, img, &jpeg.Options{Quality: 82}); err != nil {
		t.Fatal(err)
	}
	return p.Bytes(), j.Bytes()
}

func appendPNGChunk(dst []byte, tag string, payload []byte) []byte {
	dst = binary.BigEndian.AppendUint32(dst, uint32(len(payload)))
	start := len(dst)
	dst = append(dst, tag...)
	dst = append(dst, payload...)
	return binary.BigEndian.AppendUint32(dst, crc32.ChecksumIEEE(dst[start:]))
}

func TestAttachmentImageEnvelopes(t *testing.T) {
	p, j := attachmentExamples(t)
	const pType, jType = "image/png", "image/jpeg"
	wrongCRC := bytes.Clone(p)
	wrongCRC[29] ^= 1
	tooWide := bytes.Clone(p)
	binary.BigEndian.PutUint32(tooWide[16:], attachmentMaxEdge+1)
	binary.BigEndian.PutUint32(tooWide[29:], crc32.ChecksumIEEE(tooWide[12:29]))
	pWithChunk := func(tag string, payload []byte) []byte {
		return append(appendPNGChunk(bytes.Clone(p[:33]), tag, payload), p[33:]...)
	}
	jWithComment := append([]byte{0xff, 0xd8, 0xff, 0xfe, 0, 5, 'm', 's', 'g'}, j[2:]...)
	for _, tc := range []struct {
		name, mime string
		body       []byte
		want       error
	}{
		{"png", pType, p, nil},
		{"jpeg", jType, j, nil},
		{"wrong media", jType, p, errAttachmentMediaType},
		{"invalid type", "image/jpeg; x=y", j, errAttachmentMediaType},
		{"too large", pType, make([]byte, attachmentMaxBytes+1), errAttachmentTooLarge},
		{"crc", pType, wrongCRC, errAttachmentInvalidImage},
		{"dimensions", pType, tooWide, errAttachmentInvalidImage},
		{"text metadata", pType, pWithChunk("tEXt", []byte("Comment\x00source metadata")), errAttachmentInvalidImage},
		{"animation metadata", pType, pWithChunk("acTL", []byte{0, 0, 0, 1, 0, 0, 0, 0}), errAttachmentInvalidImage},
		{"wrong gamma", pType, pWithChunk("gAMA", []byte{0, 0, 0, 1}), errAttachmentInvalidImage},
		{"standard gamma", pType, pWithChunk("gAMA", binary.BigEndian.AppendUint32(nil, 45455)), nil},
		{"png trailer", pType, append(bytes.Clone(p), 0), errAttachmentInvalidImage},
		{"jpeg trailer", jType, append(bytes.Clone(j), 0), errAttachmentInvalidImage},
		{"jpeg comment", jType, jWithComment, errAttachmentInvalidImage},
		{"no jpeg end", jType, j[:len(j)-2], errAttachmentInvalidImage},
		{"second frame", jType, append(bytes.Clone(j), j...), errAttachmentInvalidImage},
	} {
		t.Run(tc.name, func(t *testing.T) {
			d, err := validateAttachmentImage(tc.body, tc.mime)
			if err != tc.want {
				t.Fatalf("error = %v, expected %v", err, tc.want)
			}
			if err == nil && d != (attachmentDimensions{2, 3}) {
				t.Fatalf("dimensions = %+v", d)
			}
		})
	}
}

func TestAttachmentImageCoreOutputs(t *testing.T) {
	data, err := os.ReadFile("../spec/conformance/attachment-images.json")
	if err != nil {
		t.Fatal(err)
	}
	var fixture struct {
		Version int `json:"fixture_version"`
		Cases   []struct {
			ID, MIME, SHA256 string
			Data             []byte `json:"bytes_base64"`
			Width, Height    uint32
		}
	}
	if err := json.Unmarshal(data, &fixture); err != nil || fixture.Version != 1 || len(fixture.Cases) < 2 {
		t.Fatalf("bad core image fixture: %v", err)
	}
	for _, c := range fixture.Cases {
		t.Run(c.ID, func(t *testing.T) {
			if fmt.Sprintf("%x", sha256.Sum256(c.Data)) != c.SHA256 {
				t.Fatal("wrong fixture digest")
			}
			d, err := validateAttachmentImage(c.Data, c.MIME)
			if err != nil || d != (attachmentDimensions{c.Width, c.Height}) {
				t.Fatalf("invalid core-produced object: %+v, %v", d, err)
			}
		})
	}
}

func TestAttachmentImageTruncation(t *testing.T) {
	p, j := attachmentExamples(t)
	for i := range p {
		if _, err := validateAttachmentImage(p[:i], "image/png"); err == nil {
			t.Fatalf("accepted PNG prefix of length %d", i)
		}
	}
	for i := range j {
		if _, err := validateAttachmentImage(j[:i], "image/jpeg"); err == nil {
			t.Fatalf("accepted JPEG prefix of length %d", i)
		}
	}
}
