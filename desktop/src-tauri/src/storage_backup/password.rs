//! OS-owned password entry for age archives. The WebView only requests encryption.
use super::Reply;
use tauri::WebviewWindow;

pub(crate) fn prompt(window: &WebviewWindow, chinese: bool, repeat: bool) -> Reply<String> {
    let owner = window.clone();
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    window
        .run_on_main_thread(move || {
            let _ = send.send(native(&owner, chinese, repeat));
        })
        .map_err(|_| "STORAGE_SECRET_REQUIRED")?;
    receive.recv().map_err(|_| "STORAGE_SECRET_REQUIRED")?
}

#[cfg(target_os = "linux")]
fn native(window: &WebviewWindow, chinese: bool, repeat: bool) -> Reply<String> {
    use gtk::prelude::*;
    let owner = window.gtk_window().map_err(|_| "STORAGE_SECRET_REQUIRED")?;
    let title = if chinese {
        "备份口令"
    } else {
        "Backup passphrase"
    };
    let confirm = if chinese {
        "确认口令"
    } else {
        "Confirm passphrase"
    };
    let cancel = if chinese { "取消" } else { "Cancel" };
    let dialog = gtk::Dialog::with_buttons(
        Some(title),
        Some(&owner),
        gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
        &[
            (cancel, gtk::ResponseType::Cancel),
            ("OK", gtk::ResponseType::Ok),
        ],
    );
    let field = |name: &str| {
        let entry = gtk::Entry::new();
        entry.set_placeholder_text(Some(name));
        entry.set_input_purpose(gtk::InputPurpose::Password);
        gtk::prelude::EntryExt::set_visibility(&entry, false);
        entry.set_max_length(1025);
        entry.set_activates_default(true);
        dialog.content_area().add(&entry);
        entry
    };
    let primary = field(title);
    let second = repeat.then(|| field(confirm));
    dialog.set_default_response(gtk::ResponseType::Ok);
    dialog.show_all();
    let accepted = dialog.run() == gtk::ResponseType::Ok;
    let result = if accepted {
        let text = primary.text();
        validate(
            text.as_str(),
            second.as_ref().map(gtk::Entry::text).as_deref(),
        )
    } else {
        Ok(None)
    };
    primary.set_text("");
    if let Some(second) = second {
        second.set_text("");
    }
    dialog.close();
    result
}

fn validate(text: &str, second: Option<&str>) -> Reply<String> {
    if !(12..=1024).contains(&text.len()) || second.is_some_and(|s| s != text) {
        return Err("STORAGE_SECRET_REQUIRED");
    }
    Ok(Some(text.into()))
}

#[cfg(windows)]
fn native(window: &WebviewWindow, chinese: bool, repeat: bool) -> Reply<String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let owner = window.hwnd().map_err(|_| "STORAGE_SECRET_REQUIRED")?;
    let title = if chinese {
        "备份口令"
    } else {
        "Backup passphrase"
    };
    let confirm = if chinese {
        "确认口令"
    } else {
        "Confirm passphrase"
    };
    let cancel = if chinese { "取消" } else { "Cancel" };
    let mut template = Vec::new();
    let style =
        WS_POPUP | WS_CAPTION | WS_SYSMENU | (DS_MODALFRAME | DS_CENTER | DS_SETFONT) as u32;
    push_dword(&mut template, style);
    push_dword(&mut template, 0);
    template.extend_from_slice(&[
        if repeat { 6 } else { 4 },
        0,
        0,
        245,
        if repeat { 112 } else { 76 },
    ]);
    template.extend_from_slice(&[0, 0]); // No menu and the system dialog class.
    push_utf16(&mut template, title);
    template.push(9);
    push_utf16(&mut template, "Segoe UI");

    let child = WS_CHILD | WS_VISIBLE;
    let entry = child | WS_BORDER | WS_TABSTOP | (ES_PASSWORD | ES_AUTOHSCROLL) as u32;
    add_item(&mut template, child, [8, 8, 228, 10], 250, 0x82, title);
    add_item(&mut template, entry, [8, 21, 228, 15], 101, 0x81, "");
    if repeat {
        add_item(&mut template, child, [8, 43, 228, 10], 251, 0x82, confirm);
        add_item(&mut template, entry, [8, 56, 228, 15], 102, 0x81, "");
    }
    let y = if repeat { 87 } else { 51 };
    add_item(
        &mut template,
        child | WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
        [126, y, 51, 16],
        IDOK as u16,
        0x80,
        "OK",
    );
    add_item(
        &mut template,
        child | WS_TABSTOP,
        [185, y, 51, 16],
        IDCANCEL as u16,
        0x80,
        cancel,
    );
    template.push(0);
    let aligned: Vec<u32> = template
        .chunks(2)
        .map(|words| u32::from(words[0]) | (u32::from(*words.get(1).unwrap_or(&0)) << 16))
        .collect();

    let mut output = WinPrompt {
        repeat,
        reply: Ok(None),
    };
    // The packed Win32 template is DWORD-aligned and lives through the modal call.
    // dialog_proc borrows the stack output only during the same call.
    let status = unsafe {
        DialogBoxIndirectParamW(
            std::ptr::null_mut(),
            aligned.as_ptr().cast(),
            owner.0,
            Some(dialog_proc),
            std::ptr::from_mut(&mut output) as isize,
        )
    };
    if status == -1 {
        Err("STORAGE_SECRET_REQUIRED")
    } else {
        output.reply
    }
}

#[cfg(windows)]
fn push_dword(template: &mut Vec<u16>, value: u32) {
    template.extend_from_slice(&[value as u16, (value >> 16) as u16]);
}

#[cfg(windows)]
fn push_utf16(template: &mut Vec<u16>, text: &str) {
    template.extend(text.encode_utf16().chain(Some(0)));
}

#[cfg(windows)]
fn add_item(
    template: &mut Vec<u16>,
    style: u32,
    bounds: [u16; 4],
    id: u16,
    class: u16,
    text: &str,
) {
    if template.len() % 2 == 1 {
        template.push(0);
    }
    push_dword(template, style);
    push_dword(template, 0);
    template.extend_from_slice(&bounds);
    template.extend_from_slice(&[id, 0xffff, class]);
    push_utf16(template, text);
    template.push(0);
}

#[cfg(windows)]
struct WinPrompt {
    repeat: bool,
    reply: Reply<String>,
}

#[cfg(windows)]
unsafe extern "system" fn dialog_proc(
    window: windows_sys::Win32::Foundation::HWND,
    message: u32,
    command: usize,
    parameter: isize,
) -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    // WM_INITDIALOG installs this invocation's state. No callback outlives the modal dialog.
    unsafe {
        if message == WM_INITDIALOG {
            SetWindowLongPtrW(window, GWLP_USERDATA, parameter);
            const EM_SETLIMITTEXT: u32 = 0x00c5;
            for id in [101, 102] {
                let control = GetDlgItem(window, id);
                if !control.is_null() {
                    SendMessageW(control, EM_SETLIMITTEXT, 1025, 0);
                }
            }
            return 1;
        }
        if message != WM_COMMAND {
            return 0;
        }
        let event = (command & 0xffff) as i32;
        if event == IDCANCEL {
            EndDialog(window, 0);
            return 1;
        }
        if event != IDOK {
            return 0;
        }
        let state = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut WinPrompt;
        if state.is_null() {
            return 0;
        }
        let read = |id| {
            let mut text = [0_u16; 1026];
            let length = GetDlgItemTextW(window, id, text.as_mut_ptr(), text.len() as i32);
            let value = String::from_utf16(&text[..length as usize]).ok();
            text.fill(0);
            std::hint::black_box(&mut text);
            SetDlgItemTextW(window, id, [0_u16].as_ptr());
            value
        };
        let primary = read(101);
        (*state).reply = if (*state).repeat {
            match (primary, read(102)) {
                (Some(first), Some(second)) => validate(&first, Some(&second)),
                _ => Err("STORAGE_SECRET_REQUIRED"),
            }
        } else {
            primary
                .as_deref()
                .ok_or("STORAGE_SECRET_REQUIRED")
                .and_then(|first| validate(first, None))
        };
        EndDialog(window, 1);
        1
    }
}
