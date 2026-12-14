package memo

import (
	"bytes"
	"context"
	"crypto/tls"
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"net/http"
	"net/netip"
	"net/smtp"
	"net/url"
	"strconv"
	"strings"
	"time"
)

// Only fixed stage names may cross the admin boundary. SMTP replies and
// network errors can contain addresses, credentials or a private URL.
type deliveryFailure string

func (f deliveryFailure) Error() string { return string(f) }
func (f deliveryFailure) Unwrap() error { return errDelivery }

func publicIP(ip net.IP) bool {
	if !ip.IsGlobalUnicast() || ip.IsPrivate() || ip.IsLoopback() || ip.IsLinkLocalUnicast() {
		return false
	}
	addr, ok := netip.AddrFromSlice(ip)
	if !ok {
		return false
	}
	addr = addr.Unmap()
	if addr.Is6() && !netip.MustParsePrefix("2000::/3").Contains(addr) {
		return false
	}
	for _, cidr := range []string{"0.0.0.0/8", "100.64.0.0/10", "192.0.0.0/24", "192.0.2.0/24", "198.18.0.0/15", "198.51.100.0/24", "203.0.113.0/24", "240.0.0.0/4", "168.63.129.16/32", "2001::/23", "2001:db8::/32", "2002::/16"} {
		if netip.MustParsePrefix(cidr).Contains(addr) {
			return false
		}
	}
	return true
}

// Validate every answer, then dial the exact checked IP. TLS still verifies
// the configured name. Do not inherit HTTP proxies or follow redirects.
func publicDial(ctx context.Context, network, address string) (net.Conn, error) {
	host, port, err := net.SplitHostPort(address)
	if err != nil {
		return nil, errDelivery
	}
	ips, err := net.DefaultResolver.LookupIPAddr(ctx, host)
	if err != nil || len(ips) == 0 {
		return nil, deliveryFailure("resolve")
	}
	for _, ip := range ips {
		if !publicIP(ip.IP) || ip.Zone != "" {
			return nil, deliveryFailure("destination")
		}
	}
	var dial net.Dialer
	for _, ip := range ips {
		conn, e := dial.DialContext(ctx, network, net.JoinHostPort(ip.IP.String(), port))
		if e == nil {
			return conn, nil
		}
	}
	return nil, deliveryFailure("connect")
}

type noticeTransport struct {
	dial      func(context.Context, string, string) (net.Conn, error)
	tlsConfig *tls.Config
}

func (s *Server) sendNotice(ctx context.Context, n notifyConfig, mail bool, msg notice, code string) error {
	tr := noticeTransport{publicDial, &tls.Config{MinVersion: tls.VersionTLS12}}
	if s.transport != nil {
		tr = *s.transport
	}
	if mail {
		return tr.email(ctx, n, msg, code)
	}
	return tr.webhook(ctx, n, msg)
}

func (t noticeTransport) webhook(ctx context.Context, n notifyConfig, msg notice) error {
	endpoint, err := url.Parse(n.Endpoint)
	if err != nil || endpoint.Scheme != "https" || endpoint.User != nil {
		return errDelivery
	}
	data, _ := json.Marshal(msg)
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, n.Endpoint, bytes.NewReader(data))
	if err != nil {
		return errDelivery
	}
	req.Header.Set("Content-Type", "application/json")
	transport := &http.Transport{DialContext: t.dial, TLSClientConfig: t.tlsConfig, DisableKeepAlives: true, MaxResponseHeaderBytes: 8192}
	defer transport.CloseIdleConnections()
	res, err := transport.RoundTrip(req)
	if err != nil {
		var failure deliveryFailure
		if errors.As(err, &failure) {
			return failure
		}
		return errDelivery
	}
	_ = res.Body.Close()
	if res.StatusCode < 200 || res.StatusCode > 299 {
		return errDelivery
	}
	return nil
}

func (t noticeTransport) email(ctx context.Context, n notifyConfig, msg notice, code string) error {
	raw, err := t.dial(ctx, "tcp", net.JoinHostPort(n.Host, strconv.Itoa(n.Port)))
	if err != nil {
		var failure deliveryFailure
		if errors.As(err, &failure) {
			return failure
		}
		return deliveryFailure("connect")
	}
	defer func() { _ = raw.Close() }()
	stop := context.AfterFunc(ctx, func() { _ = raw.Close() })
	defer stop()
	if err = raw.SetDeadline(time.Now().Add(6 * time.Second)); err != nil {
		return errDelivery
	}
	cfg := t.tlsConfig.Clone()
	cfg.ServerName = n.Host
	conn := raw
	if n.TLS == "tls" {
		secured := tls.Client(raw, cfg)
		if err = secured.HandshakeContext(ctx); err != nil {
			return deliveryFailure("smtp_tls")
		}
		conn = secured
	}
	c, err := smtp.NewClient(conn, n.Host)
	if err != nil {
		return deliveryFailure("smtp_greeting")
	}
	defer func() { _ = c.Close() }()
	if n.TLS != "tls" && c.StartTLS(cfg) != nil {
		return deliveryFailure("smtp_starttls")
	}
	if n.User != "" && c.Auth(smtp.PlainAuth("", n.User, n.Secret, n.Host)) != nil {
		return deliveryFailure("smtp_auth")
	}
	if c.Mail(n.From) != nil {
		return deliveryFailure("smtp_from")
	}
	if c.Rcpt(n.Recipient) != nil {
		return deliveryFailure("smtp_recipient")
	}
	w, err := c.Data()
	if err != nil {
		return deliveryFailure("smtp_content")
	}
	body := map[string]string{"capacity": "Image storage is nearly full", "disk": "Database disk space is low", "warning": "Image storage threshold reached", "invalid": "Some images are unavailable", "server": "Repeated service errors", "recentErrors": "Recent service errors", "password": "Administrator password changed", "login": "Administrator login limit reached", "registered": "New account registered", "backup": "Local backup", "offsite": "Offsite backup verification", "restore": "Restore drill", "gc": "Image collection", "test": "Notification test"}[msg.Event]
	content := "DJHX MEMO\r\n" + body + " (" + msg.State + ")\r\n" + msg.Time + "\r\nOpen your instance administration page for details."
	if code != "" {
		content = "DJHX MEMO\r\nEmail verification code: " + code + "\r\nValid for 10 minutes. Never share this code."
	}
	_, err = fmt.Fprintf(w, "From: %s\r\nTo: %s\r\nSubject: [DJHX MEMO] %s - %s\r\nDate: %s\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n%s\r\n", n.From, n.Recipient, body, strings.ToUpper(msg.State), time.Now().Format(time.RFC1123Z), content)
	if err != nil || w.Close() != nil {
		return deliveryFailure("smtp_submit")
	}
	_ = c.Quit()
	return nil
}
