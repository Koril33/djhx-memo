//! Apply the pipe convention once, before line splitting or note decoding.
use std::io::{self, BufRead, BufReader, Read};

const BOM: &[u8] = b"\xef\xbb\xbf";

struct Pipe<R> {
    source: R,
    check: bool,
    pending: io::Cursor<Vec<u8>>,
}

pub fn stdin_secrets(keep: bool) -> impl BufRead {
    pipe(io::stdin().lock(), keep)
}

pub fn pipe<R: Read>(source: R, keep: bool) -> impl BufRead {
    BufReader::new(Pipe {
        source,
        check: !keep,
        pending: io::Cursor::default(),
    })
}

impl<R: Read> Read for Pipe<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if self.check {
            // A one-byte secret followed by LF must not wait for the next line.
            while self.pending.get_ref().len() < BOM.len() {
                let mut byte = [0];
                match self.source.read(&mut byte) {
                    Ok(0) => break,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                    Ok(_) => self.pending.get_mut().push(byte[0]),
                }
                if !BOM.starts_with(self.pending.get_ref()) {
                    break;
                }
            }
            self.check = false;
            if self.pending.get_ref() == BOM {
                self.pending.get_mut().clear();
            }
        }
        let n = self.pending.read(out)?;
        if n > 0 {
            return Ok(n);
        }
        self.source.read(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::secret_line;

    #[test]
    fn prefix_is_per_stream_not_per_secret() {
        for keep in [true, false] {
            let bytes = "\u{feff}\u{feff} a \r\n\u{feff}b".as_bytes();
            let mut input = pipe(BufReader::with_capacity(1, bytes), keep);
            assert_eq!(
                secret_line(&mut input).unwrap(),
                if keep {
                    "\u{feff}\u{feff} a "
                } else {
                    "\u{feff} a "
                }
            );
            assert_eq!(secret_line(&mut input).unwrap(), "\u{feff}b");
        }
        for bytes in [&BOM[..1], &BOM[..2], BOM, b"\n"] {
            assert!(secret_line(&mut pipe(bytes, false)).is_err());
        }
    }

    #[test]
    fn limit_includes_newline_after_optional_removal() {
        for ending in ["", "\n", "\r\n"] {
            let line = format!("\u{feff}{}{ending}", "x".repeat(8192 - ending.len()));
            assert!(secret_line(&mut pipe(line.as_bytes(), false)).is_ok());
            assert!(secret_line(&mut pipe(line.as_bytes(), true)).is_err());
        }
    }
}
