//! Current-user-restricted Named Pipe IPC helper with minimal JSON-RPC 2.0 framing.
use std::{
    ffi::c_void,
    fs::OpenOptions,
    io::{Read, Write},
    mem::size_of,
    ptr,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, GetLastError, HANDLE, INVALID_HANDLE_VALUE, LocalFree},
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        },
        GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
        TokenUser,
    },
    Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX},
    System::{
        Pipes::{CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT},
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
};

struct HandleGuard(HANDLE);
impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe { CloseHandle(self.0) };
        }
    }
}

struct LocalMemGuard(*mut c_void);
impl Drop for LocalMemGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { LocalFree(self.0) };
        }
    }
}

/// Security attributes owning an allocated `SECURITY_DESCRIPTOR` freed cleanly on drop.
pub struct PipeSecurity {
    sd: PSECURITY_DESCRIPTOR,
    pub attrs: SECURITY_ATTRIBUTES,
}

impl Drop for PipeSecurity {
    fn drop(&mut self) {
        if !self.sd.is_null() {
            unsafe { LocalFree(self.sd) };
        }
    }
}

/// Returns the current process owner's SID string (e.g. `S-1-5-21-...`).
pub fn current_user_sid() -> Result<String, String> {
    let mut tok: HANDLE = ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok) } == 0 {
        return Err(format!("OpenProcessToken failed: {}", unsafe {
            GetLastError()
        }));
    }
    let _tok_guard = HandleGuard(tok);

    let mut needed = 0u32;
    unsafe { GetTokenInformation(tok, TokenUser, ptr::null_mut(), 0, &mut needed) };
    if needed == 0 {
        return Err(format!("GetTokenInformation size failed: {}", unsafe {
            GetLastError()
        }));
    }
    let mut buf = vec![0u8; needed as usize];
    if unsafe {
        GetTokenInformation(
            tok,
            TokenUser,
            buf.as_mut_ptr() as *mut c_void,
            needed,
            &mut needed,
        )
    } == 0
    {
        return Err(format!("GetTokenInformation failed: {}", unsafe {
            GetLastError()
        }));
    }
    let token_user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    let mut sid_w: *mut u16 = ptr::null_mut();
    if unsafe { ConvertSidToStringSidW(token_user.User.Sid, &mut sid_w) } == 0 || sid_w.is_null() {
        return Err(format!("ConvertSidToStringSidW failed: {}", unsafe {
            GetLastError()
        }));
    }
    let _sid_guard = LocalMemGuard(sid_w as *mut c_void);
    let mut len = 0usize;
    unsafe {
        while *sid_w.add(len) != 0 {
            len += 1;
        }
        Ok(String::from_utf16_lossy(std::slice::from_raw_parts(
            sid_w, len,
        )))
    }
}

/// Builds a strict SDDL granting full access only to SYSTEM, Administrators, and the current user SID.
pub fn current_user_pipe_sddl() -> Result<String, String> {
    let sid = current_user_sid()?;
    Ok(format!("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;{sid})"))
}

pub fn build_pipe_security() -> Result<PipeSecurity, String> {
    let sddl = current_user_pipe_sddl()?;
    let wide: Vec<u16> = sddl.encode_utf16().chain([0]).collect();
    let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide.as_ptr(),
            1,
            &mut sd,
            ptr::null_mut(),
        )
    } == 0
    {
        return Err(format!(
            "ConvertStringSecurityDescriptorToSecurityDescriptorW failed: {}",
            unsafe { GetLastError() }
        ));
    }
    Ok(PipeSecurity {
        sd,
        attrs: SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        },
    })
}

/// Creates a local-only, current-user-ACL duplex Named Pipe (`PIPE_REJECT_REMOTE_CLIENTS`).
pub fn create_user_named_pipe(pipe_name: &str, first_instance: bool) -> Result<HANDLE, String> {
    let sec = build_pipe_security()?;
    let wide: Vec<u16> = pipe_name.encode_utf16().chain([0]).collect();
    let open_mode = PIPE_ACCESS_DUPLEX
        | if first_instance {
            FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            0
        };
    let h = unsafe {
        CreateNamedPipeW(
            wide.as_ptr(),
            open_mode,
            PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            64 * 1024,
            64 * 1024,
            0,
            &sec.attrs,
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return Err(format!("CreateNamedPipeW failed: {}", unsafe {
            GetLastError()
        }));
    }
    Ok(h)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RpcRequest {
    pub id: u64,
    pub method: String,
    pub params_json: String,
}

fn extract_json_str(src: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let pos = src.find(&needle)?;
    let after_colon = src[pos + needle.len()..].trim_start().strip_prefix(':')?;
    let rest = after_colon.trim_start().strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            },
            '"' => return Some(out),
            _ => out.push(c),
        }
    }
    None
}

fn extract_json_u64(src: &str, key: &str) -> Option<u64> {
    let needle = format!("\"{key}\"");
    let pos = src.find(&needle)?;
    let after_colon = src[pos + needle.len()..].trim_start().strip_prefix(':')?;
    let digits: String = after_colon
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

pub fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out
}

pub fn parse_jsonrpc_request(line: &str) -> Result<RpcRequest, String> {
    let trimmed = line.trim();
    if extract_json_str(trimmed, "jsonrpc").as_deref() != Some("2.0") {
        return Err("missing or invalid jsonrpc version".to_string());
    }
    let id = extract_json_u64(trimmed, "id").ok_or_else(|| "missing numeric id".to_string())?;
    let method =
        extract_json_str(trimmed, "method").ok_or_else(|| "missing method".to_string())?;
    Ok(RpcRequest {
        id,
        method,
        params_json: "{}".to_string(),
    })
}

pub fn format_jsonrpc_request(id: u64, method: &str, params_json: &str) -> String {
    format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"method\":\"{}\",\"params\":{params_json}}}\n",
        json_escape(method)
    )
}

pub fn format_jsonrpc_result(id: u64, result_json: &str) -> String {
    format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{result_json}}}\n")
}

pub fn format_jsonrpc_error(id: u64, code: i32, message: &str) -> String {
    format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"error\":{{\"code\":{code},\"message\":\"{}\"}}}}\n",
        json_escape(message)
    )
}

pub fn send_jsonrpc_over_pipe(pipe_name: &str, payload: &str) -> Result<String, String> {
    let mut f = OpenOptions::new()
        .read(true)
        .write(true)
        .open(pipe_name)
        .map_err(|e| format!("cannot open pipe {pipe_name}: {e}"))?;
    f.write_all(payload.as_bytes())
        .map_err(|e| format!("pipe write failed: {e}"))?;
    f.flush().map_err(|e| format!("pipe flush failed: {e}"))?;
    let mut buf = vec![0u8; 4096];
    let n = f
        .read(&mut buf)
        .map_err(|e| format!("pipe read failed: {e}"))?;
    Ok(String::from_utf8_lossy(&buf[..n]).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::{
        Foundation::ERROR_PIPE_CONNECTED,
        System::Pipes::{ConnectNamedPipe, DisconnectNamedPipe},
    };

    #[test]
    fn sddl_restricts_to_current_user_never_everyone() {
        let sddl = current_user_pipe_sddl().unwrap();
        assert!(sddl.starts_with("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;S-1-"), "{sddl}");
        assert!(!sddl.contains(";;;WD)"), "must not allow Everyone: {sddl}");
    }

    #[test]
    fn jsonrpc_named_pipe_round_trip() {
        let pipe_name = format!(r"\\.\pipe\winrust-ipc-test-{}", std::process::id());
        let pipe = create_user_named_pipe(&pipe_name, true).unwrap();
        let raw = pipe as usize;
        let server = std::thread::spawn(move || {
            let h = raw as HANDLE;
            let connected = unsafe { ConnectNamedPipe(h, ptr::null_mut()) };
            if connected != 0 || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED {
                let mut f = unsafe { std::fs::File::from_raw_handle(h as _) };
                let mut buf = [0u8; 1024];
                let n = f.read(&mut buf).unwrap();
                let req = parse_jsonrpc_request(&String::from_utf8_lossy(&buf[..n])).unwrap();
                assert_eq!(req.id, 1);
                assert_eq!(req.method, "ping");
                let reply = format_jsonrpc_result(req.id, r#"{"status":"ok"}"#);
                f.write_all(reply.as_bytes()).unwrap();
                f.flush().unwrap();
                unsafe { DisconnectNamedPipe(h) };
                // f drops and closes handle cleanly
            } else {
                unsafe { CloseHandle(h) };
                panic!("ConnectNamedPipe failed");
            }
        });

        let req = format_jsonrpc_request(1, "ping", "{}");
        let resp = send_jsonrpc_over_pipe(&pipe_name, &req).unwrap();
        assert!(resp.contains(r#""result":{"status":"ok"}"#), "{resp}");
        server.join().unwrap();
    }
}
