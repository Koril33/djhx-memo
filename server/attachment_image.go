package memo

import (
	"bytes"
	"encoding/binary"
	"errors"
	"hash/crc32"
)

const attachmentMaxBytes = 3 * 1024 * 1024
const attachmentMaxEdge = 2048
const attachmentMaxRecords = 65536
const attachmentMaxJPEGScans = 64

var (
	errAttachmentInvalidImage = errors.New("invalid attachment image structure")
	errAttachmentMediaType    = errors.New("attachment MIME does not match image signature")
	errAttachmentTooLarge     = errors.New("attachment image exceeds byte limit")
)

type attachmentDimensions struct{ width, height uint32 }

func (d attachmentDimensions) valid() bool {
	return d.width > 0 && d.height > 0 && d.width <= attachmentMaxEdge && d.height <= attachmentMaxEdge
}

// validateAttachmentImage checks the entire envelope of final client-encoded
// bytes. The caller still needs authenticated streaming bounds, byte-count and
// digest verification. This deliberately does not decompress or decode pixels.
func validateAttachmentImage(body []byte, mime string) (attachmentDimensions, error) {
	if len(body) > attachmentMaxBytes {
		return attachmentDimensions{}, errAttachmentTooLarge
	}
	switch mime {
	case "image/png":
		const signature = "\x89PNG\r\n\x1a\n"
		if !bytes.HasPrefix(body, []byte(signature)) {
			break
		}
		if d, ok := checkAttachmentPNG(body[len(signature):]); ok {
			return d, nil
		}
		return attachmentDimensions{}, errAttachmentInvalidImage
	case "image/jpeg":
		if !bytes.HasPrefix(body, []byte{0xff, 0xd8}) {
			break
		}
		if d, ok := checkAttachmentJPEG(body[2:]); ok {
			return d, nil
		}
		return attachmentDimensions{}, errAttachmentInvalidImage
	}
	return attachmentDimensions{}, errAttachmentMediaType
}

func checkAttachmentPNG(chunks []byte) (d attachmentDimensions, ok bool) {
	var color, depth byte
	var paletteEntries int
	var hasData, dataBytes, transparency, srgb, gamma, chroma bool
	for record := 0; record < attachmentMaxRecords && len(chunks) >= 12; record++ {
		n := binary.BigEndian.Uint32(chunks)
		if n > uint32(len(chunks)-12) {
			return d, false
		}
		tag := string(chunks[4:8])
		payload := chunks[8 : 8+n]
		if binary.BigEndian.Uint32(chunks[8+n:]) != crc32.ChecksumIEEE(chunks[4:8+n]) {
			return d, false
		}
		chunks = chunks[12+n:]
		// The whitelist has no chunks between the IDAT run and IEND.
		if (record == 0 && tag != "IHDR") || (hasData && tag != "IDAT" && tag != "IEND") {
			return d, false
		}
		switch tag {
		case "IHDR":
			if record != 0 || n != 13 || payload[10] != 0 || payload[11] != 0 || payload[12] > 1 {
				return d, false
			}
			d = attachmentDimensions{binary.BigEndian.Uint32(payload), binary.BigEndian.Uint32(payload[4:])}
			depth, color = payload[8], payload[9]
			if !d.valid() || !validPNGDepth(color, depth) {
				return d, false
			}
		case "PLTE":
			if paletteEntries != 0 || transparency || color == 0 || color == 4 || n == 0 || n%3 != 0 || n > 768 {
				return d, false
			}
			paletteEntries = int(n / 3)
			if color == 3 && paletteEntries > 1<<depth {
				return d, false
			}
		case "tRNS":
			if transparency || !validPNGTransparency(color, depth, paletteEntries, payload) {
				return d, false
			}
			transparency = true
		case "sRGB":
			if srgb || paletteEntries != 0 || n != 1 || payload[0] > 3 {
				return d, false
			}
			srgb = true
		case "gAMA":
			if gamma || paletteEntries != 0 || n != 4 || binary.BigEndian.Uint32(payload) != 45455 {
				return d, false
			}
			gamma = true
		case "cHRM":
			const size = 8 * 4
			if chroma || paletteEntries != 0 || n != size {
				return d, false
			}
			for i, v := range [...]uint32{31270, 32900, 64000, 33000, 30000, 60000, 15000, 6000} {
				if binary.BigEndian.Uint32(payload[4*i:]) != v {
					return d, false
				}
			}
			chroma = true
		case "IDAT":
			if color == 3 && paletteEntries == 0 {
				return d, false
			}
			hasData = true
			dataBytes = dataBytes || n != 0
		case "IEND":
			return d, dataBytes && n == 0 && len(chunks) == 0
		default:
			return d, false
		}
	}
	return d, false
}

func validPNGDepth(color, depth byte) bool {
	switch color {
	case 0:
		return depth == 1 || depth == 2 || depth == 4 || depth == 8 || depth == 16
	case 3:
		return depth == 1 || depth == 2 || depth == 4 || depth == 8
	case 2, 4, 6:
		return depth == 8 || depth == 16
	}
	return false
}

func validPNGTransparency(color, depth byte, palette int, data []byte) bool {
	switch color {
	case 0, 2:
		want := 2
		if color == 2 {
			want = 6
		}
		if len(data) != want {
			return false
		}
		for i := 0; i < want; i += 2 {
			if uint32(binary.BigEndian.Uint16(data[i:])) >= uint32(1)<<depth {
				return false
			}
		}
		return true
	case 3:
		return len(data) > 0 && len(data) <= palette
	}
	return false
}

type attachmentJPEGFrame struct {
	dim         attachmentDimensions
	components  int
	progressive bool
	quant       [3]byte
}

func checkAttachmentJPEG(body []byte) (attachmentDimensions, bool) {
	var f attachmentJPEGFrame
	var seenComponents, quantization, huffman byte
	var inScan, sawScanData bool
	var restartInterval uint16
	var expectedRestart byte
	records, scans := 0, 0
	for len(body) > 0 && records < attachmentMaxRecords {
		if inScan {
			i := bytes.IndexByte(body, 0xff)
			if i < 0 {
				break
			}
			sawScanData = sawScanData || i > 0
			body = body[i:]
		}
		if body[0] != 0xff {
			break
		}
		for len(body) > 0 && body[0] == 0xff {
			body = body[1:]
		}
		if len(body) == 0 {
			break
		}
		marker := body[0]
		body = body[1:]
		if inScan && marker == 0 {
			sawScanData = true
			continue // stuffed 0xff byte, not a new segment
		}
		if marker >= 0xd0 && marker <= 0xd7 {
			if !inScan || restartInterval == 0 || marker != 0xd0+expectedRestart || !sawScanData {
				break
			}
			expectedRestart = (expectedRestart + 1) % 8
			sawScanData = false
			continue
		}
		if inScan && !sawScanData {
			break
		}
		inScan = false
		if marker == 0xd9 {
			return f.dim, len(body) == 0 && f.components != 0 && seenComponents == (1<<f.components)-1
		}
		if len(body) < 2 {
			break
		}
		n := int(binary.BigEndian.Uint16(body))
		if n < 2 || n > len(body) {
			break
		}
		data := body[2:n]
		body = body[n:]
		records++
		switch marker {
		case 0xe0: // APP0 is allowed only as the initial, thumbnail-free JFIF segment.
			if records != 1 || len(data) != 14 || string(data[:5]) != "JFIF\x00" || data[5] != 1 || data[6] > 2 || data[7] > 2 || data[12] != 0 || data[13] != 0 {
				return f.dim, false
			}
		case 0xc0, 0xc2:
			if f.components != 0 || !f.parseFrame(data, marker == 0xc2) {
				return f.dim, false
			}
		case 0xdb:
			mask := jpegQuantizationTables(data)
			if mask == 0 {
				return f.dim, false
			}
			quantization |= mask
		case 0xc4:
			mask := jpegHuffmanTables(data)
			if mask == 0 {
				return f.dim, false
			}
			huffman |= mask
		case 0xdd:
			if len(data) != 2 {
				return f.dim, false
			}
			restartInterval = binary.BigEndian.Uint16(data)
		case 0xda:
			scans++
			mask, ok := f.scanComponents(data, quantization, huffman)
			if !ok || scans > attachmentMaxJPEGScans {
				return f.dim, false
			}
			if !f.progressive && mask&seenComponents != 0 {
				return f.dim, false
			}
			seenComponents |= mask
			inScan, sawScanData, expectedRestart = true, false, 0
		default:
			return f.dim, false
		}
	}
	return f.dim, false
}

func (f *attachmentJPEGFrame) parseFrame(data []byte, progressive bool) bool {
	if len(data) < 6 || data[0] != 8 || (data[5] != 1 && data[5] != 3) || len(data) != 6+3*int(data[5]) {
		return false
	}
	f.dim = attachmentDimensions{uint32(binary.BigEndian.Uint16(data[3:])), uint32(binary.BigEndian.Uint16(data[1:]))}
	if !f.dim.valid() {
		return false
	}
	f.components, f.progressive = int(data[5]), progressive
	var sum int
	for i := 0; i < f.components; i++ {
		p := data[6+3*i:]
		h, v := p[1]>>4, p[1]&15
		if p[0] != byte(i+1) || h < 1 || h > 4 || v < 1 || v > 4 || p[2] > 3 {
			return false
		}
		f.quant[i] = p[2]
		sum += int(h) * int(v)
	}
	return sum <= 10
}

func (f attachmentJPEGFrame) scanComponents(data []byte, quantization, huffman byte) (byte, bool) {
	if len(data) < 6 || data[0] == 0 || int(data[0]) > f.components || len(data) != 4+2*int(data[0]) {
		return 0, false
	}
	ss, se, approx := data[len(data)-3], data[len(data)-2], data[len(data)-1]
	ah, al := approx>>4, approx&15
	var mask byte
	for i := 0; i < int(data[0]); i++ {
		component, tables := data[1+i*2], data[2+i*2]
		if component == 0 || int(component) > f.components || tables>>4 > 3 || tables&15 > 3 {
			return 0, false
		}
		bit := byte(1 << (component - 1))
		if mask&bit != 0 || quantization&(1<<f.quant[component-1]) == 0 {
			return 0, false
		}
		if (!f.progressive || (ss == 0 && ah == 0)) && huffman&(1<<(tables>>4)) == 0 {
			return 0, false
		}
		if (!f.progressive || ss != 0) && huffman&(1<<(4+(tables&15))) == 0 {
			return 0, false
		}
		mask |= bit
	}
	if !f.progressive {
		return mask, ss == 0 && se == 63 && approx == 0
	}
	return mask, se <= 63 && ((ss == 0 && se == 0) || (ss > 0 && se >= ss && data[0] == 1)) && al <= 13 && (ah == 0 || ah == al+1)
}

func jpegQuantizationTables(data []byte) byte {
	if len(data)%65 != 0 {
		return 0
	}
	var mask byte
	for len(data) != 0 {
		if data[0] > 3 || bytes.IndexByte(data[1:65], 0) >= 0 {
			return 0
		}
		mask |= 1 << data[0]
		data = data[65:]
	}
	return mask
}

func jpegHuffmanTables(data []byte) byte {
	var mask byte
	for len(data) > 0 {
		if len(data) < 17 || data[0]>>4 > 1 || data[0]&15 > 3 {
			return 0
		}
		n, codes := 0, 1
		for _, count := range data[1:17] {
			n += int(count)
			codes = 2*codes - int(count)
			if codes <= 0 {
				return 0
			}
		}
		if n == 0 || n > 256 || n+17 > len(data) {
			return 0
		}
		mask |= 1 << (4*(data[0]>>4) + (data[0] & 15))
		data = data[17+n:]
	}
	return mask
}
