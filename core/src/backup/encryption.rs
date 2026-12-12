//! Age v1 framing and resource admission before key derivation.

use super::*;
use age::secrecy::SecretString;
use std::io::{BufRead, BufReader, Cursor};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const HEADER_MAX: u64 = 16 * 1024;
const WORK_FACTOR: u8 = 16;
const KDF_DEADLINE: Duration = Duration::from_secs(30);
static KDF: Mutex<()> = Mutex::new(());

fn secret(input: Option<&str>) -> Result<SecretString> {
    let input = input.ok_or(BackupError::Secret)?;
    if !(12..=1024).contains(&input.len()) {
        return Err(BackupError::Format);
    }
    Ok(SecretString::from(input.to_owned()))
}

struct Limited<R> {
    inner: R,
    left: u64,
}

impl<R: Read> Read for Limited<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let n = (buffer.len() as u64).min(self.left.saturating_add(1)) as usize;
        let read = self.inner.read(&mut buffer[..n])?;
        self.left = self
            .left
            .checked_sub(read as u64)
            .ok_or(io::ErrorKind::FileTooLarge)?;
        Ok(read)
    }
}

fn ascii_base64(s: &[u8], size: usize) -> bool {
    s.len() == size
        && s.iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))
}

fn header(input: &mut impl BufRead) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut spans = [0; 5];
    for end in &mut spans[1..] {
        input
            .take(HEADER_MAX + 1 - bytes.len() as u64)
            .read_until(b'\n', &mut bytes)
            .map_err(|_| BackupError::Auth)?;
        if bytes.len() as u64 > HEADER_MAX {
            return Err(BackupError::KdfLimit);
        }
        *end = bytes.len();
    }
    let line = |i: usize| {
        bytes
            .get(spans[i]..spans[i + 1])
            .and_then(|s| s.strip_suffix(b"\n"))
    };
    if line(0) != Some(b"age-encryption.org/v1") {
        return Err(BackupError::Version);
    }
    let stanza = line(1)
        .and_then(|s| s.strip_prefix(b"-> scrypt "))
        .ok_or(BackupError::Format)?;
    let mut fields = stanza.split(|b| *b == b' ');
    if !fields.next().is_some_and(|s| ascii_base64(s, 22)) {
        return Err(BackupError::Format);
    }
    let factor = fields.next().ok_or(BackupError::Format)?;
    if factor != b"16" {
        return Err(
            if factor.iter().all(u8::is_ascii_digit) && (factor.len() > 2 || factor >= &b"17"[..]) {
                BackupError::KdfLimit
            } else {
                BackupError::Format
            },
        );
    }
    if fields.next().is_some()
        || !line(2).is_some_and(|s| ascii_base64(s, 43))
        || !line(3)
            .and_then(|s| s.strip_prefix(b"--- "))
            .is_some_and(|s| ascii_base64(s, 43))
    {
        return Err(BackupError::Format);
    }
    Ok(bytes)
}

fn kdf_finished(start: Instant, canceled: &AtomicBool) -> Result<()> {
    check_cancel(canceled)?;
    if start.elapsed() > KDF_DEADLINE {
        return Err(BackupError::Timeout);
    }
    Ok(())
}

pub(super) fn decrypt(
    input: impl Read,
    destination: &Path,
    passphrase: Option<&str>,
    available: u64,
    canceled: &AtomicBool,
) -> Result<(u64, String)> {
    check_cancel(canceled)?;
    let mut input = BufReader::with_capacity(
        BUFFER,
        Limited {
            inner: input,
            left: AGE_MAX,
        },
    );
    let header = header(&mut input)?;
    let reader =
        age::Decryptor::new(Cursor::new(header).chain(input)).map_err(|_| BackupError::Auth)?;
    if !reader.is_scrypt() {
        return Err(BackupError::Format);
    }
    let phrase = secret(passphrase)?;
    let guard = KDF.try_lock().map_err(|_| BackupError::Busy)?;
    check_cancel(canceled)?;
    let start = Instant::now();
    let mut identity = age::scrypt::Identity::new(phrase);
    identity.set_max_work_factor(WORK_FACTOR);
    let decrypted = reader.decrypt(std::iter::once(&identity as &dyn age::Identity));
    kdf_finished(start, canceled)?;
    drop(guard);
    let decrypted = decrypted.map_err(|_| BackupError::Auth)?;
    let mut output = File::create_new(destination)?;
    let result = stream(
        decrypted,
        &mut output,
        ZIP_MAX.min(available),
        canceled,
        |error| {
            if error.kind() == io::ErrorKind::FileTooLarge {
                BackupError::Limit
            } else {
                BackupError::Auth
            }
        },
    )?;
    output.sync_all()?;
    Ok(result)
}

pub(super) fn encrypt(
    input: File,
    output: &mut File,
    passphrase: &str,
    canceled: &AtomicBool,
) -> Result<()> {
    check_cancel(canceled)?;
    let phrase = secret(Some(passphrase))?;
    let guard = KDF.try_lock().map_err(|_| BackupError::Busy)?;
    check_cancel(canceled)?;
    let start = Instant::now();
    let mut recipient = age::scrypt::Recipient::new(phrase);
    recipient.set_work_factor(WORK_FACTOR);
    let encryptor =
        age::Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient));
    kdf_finished(start, canceled)?;
    drop(guard);
    let mut encrypted = encryptor
        .map_err(|_| BackupError::Auth)?
        .wrap_output(&mut *output)?;
    stream(input, &mut encrypted, ZIP_MAX, canceled, BackupError::from)?;
    encrypted.finish()?;
    output.sync_all()?;
    Ok(())
}
