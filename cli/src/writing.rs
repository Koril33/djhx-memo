use crate::{Result, storage::Session};
use djhx_memo_core::StoragePaths;
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    fs::File,
    io::{self, IsTerminal, Read, Write},
    path::Path,
    process::Command,
};
use uuid::Uuid;

pub fn read_bytes(reader: impl Read) -> Result<Vec<u8>> {
    // Core permits CRLF expansion and a BOM before checking the normalized 1 MiB limit.
    const LIMIT: u64 = 2 * 1024 * 1024 + 3;
    let mut bytes = Vec::new();
    reader
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "INPUT_READ_FAILED")?;
    if bytes.len() as u64 > LIMIT {
        return Err("NOTE_TOO_LARGE".into());
    }
    Ok(bytes)
}

#[cfg(windows)]
fn words(value: &str) -> Result<Vec<OsString>> {
    use std::{os::windows::ffi::OsStringExt, slice};
    use windows_sys::Win32::{Foundation::LocalFree, UI::Shell::CommandLineToArgvW};
    let line: Vec<u16> = value.encode_utf16().chain([0]).collect();
    let mut n = 0;
    // CommandLineToArgvW returns a single LocalAlloc block for the strings and pointers.
    unsafe {
        let argv = CommandLineToArgvW(line.as_ptr(), &mut n);
        if argv.is_null() {
            return Err("INVALID_EDITOR".into());
        }
        let args = slice::from_raw_parts(argv, n as usize)
            .iter()
            .map(|&arg| {
                let mut len = 0;
                while *arg.add(len) != 0 {
                    len += 1
                }
                OsString::from_wide(slice::from_raw_parts(arg, len))
            })
            .collect();
        LocalFree(argv.cast());
        Ok(args)
    }
}
#[cfg(not(windows))]
fn words(value: &str) -> Result<Vec<OsString>> {
    Ok(shlex::split(value)
        .ok_or("INVALID_EDITOR")?
        .into_iter()
        .map(OsString::from)
        .collect())
}

fn editor(path: &Path) -> Result<()> {
    let setting = ["VISUAL", "EDITOR"]
        .iter()
        .filter_map(std::env::var_os)
        .find(|s| !s.is_empty())
        .unwrap_or_else(|| if cfg!(windows) { "notepad.exe" } else { "vi" }.into());
    let args = if Path::new(&setting).is_file() {
        vec![setting]
    } else {
        words(setting.to_str().ok_or("INVALID_EDITOR")?.trim())?
    };
    let (program, args) = args.split_first().ok_or("INVALID_EDITOR")?;
    if Command::new(program)
        .args(args)
        .arg(path)
        .stdout(io::stderr())
        .status()
        .map_err(|_| "EDITOR_START_FAILED")?
        .success()
    {
        Ok(())
    } else {
        Err("EDITOR_FAILED".into())
    }
}

pub fn write_note(
    session: Session,
    paths: &StoragePaths,
    id: Option<&str>,
    expected: Option<&str>,
    append: bool,
    force_editor: bool,
) -> Result<Value> {
    let note = id.map(|id| session.note(id)).transpose()?;
    let generation = note.as_ref().and_then(|n| n["generation"].as_str());
    if expected.is_some() && expected != generation {
        return Err("LOCAL_GENERATION_CONFLICT".into());
    }
    let original = note
        .as_ref()
        .and_then(|n| n["content"].as_str())
        .unwrap_or("");
    let space = session.space.clone();
    let dataset = session.dataset.clone();
    drop(session);
    let commit = |bytes| {
        let input = String::from_utf8(bytes).map_err(|_| "INVALID_UTF8")?;
        let choices =
            djhx_memo_core::native_dataset_choices(paths.clone(), crate::storage::APP_ID.into())
                .map_err(|_| "DATASET_CHANGED")?;
        if !choices.iter().any(|d| d.active && d.dataset_id == dataset) {
            return Err("DATASET_CHANGED".into());
        }
        let app = Session::open(paths, Some(&space))?;
        if app.dataset != dataset {
            return Err("DATASET_CHANGED".into());
        }
        let content = if append {
            format!("{original}{input}")
        } else {
            input
        };
        let request = if let Some(id) = id {
            let current = app.note(id)?;
            if current["id"] != id || current["generation"].as_str() != generation {
                return Err("LOCAL_GENERATION_CONFLICT".into());
            }
            json!({"action":"save","id":id,"expected_generation":generation,"content":content})
        } else {
            json!({"action":"create","request_id":Uuid::new_v4().to_string(),"content":content})
        };
        app.call(request)
    };
    if !force_editor && !io::stdin().is_terminal() {
        return commit(read_bytes(io::stdin().lock())?);
    }
    let mut temp = tempfile::Builder::new()
        .prefix("mxm-")
        .suffix(".md")
        .tempfile_in(&paths.state)
        .map_err(|_| "DRAFT_CREATE_FAILED")?;
    if !append {
        temp.write_all(original.as_bytes())
            .map_err(|_| "DRAFT_WRITE_FAILED")?
    }
    let (file, path) = temp.keep().map_err(|_| "DRAFT_CREATE_FAILED")?;
    drop(file);
    let result = editor(&path)
        .and_then(|_| read_bytes(File::open(&path).map_err(|_| "DRAFT_READ_FAILED")?))
        .and_then(commit);
    match result {
        Ok(value) => {
            if std::fs::remove_file(&path).is_err() {
                eprintln!("编辑稿保留于 {}", path.display())
            }
            Ok(value)
        }
        Err(error) => {
            eprintln!("编辑稿保留于 {}", path.display());
            Err(error)
        }
    }
}
