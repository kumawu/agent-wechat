use std::{io::Write, path::Path, sync::OnceLock};

fn enabled(root: &Path) -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var_os("AGENT_WECHAT_SERVE_DIAGNOSTICS").as_deref()
            == Some(std::ffi::OsStr::new("1"))
            || root.join("serve-diagnostics.on").exists()
    })
}

pub(crate) fn record(root: &Path, location: &'static str, error: &anyhow::Error) {
    if !enabled(root) {
        return;
    }
    let mut chain = Vec::new();
    for cause in error.chain().take(32) {
        let item = if let Some(e) = cause.downcast_ref::<std::io::Error>() {
            format!("io:{:?}:os={:?}", e.kind(), e.raw_os_error())
        } else if let Some(e) = cause.downcast_ref::<wechat_protocol::transport::TransportError>() {
            format!("transport:{e:?}")
        } else if let Some((name, _)) = wechat_error::codes::ALL
            .iter()
            .find(|(_, code)| cause.to_string() == code.as_str())
        {
            format!("code:{name}")
        } else {
            "redacted".to_owned()
        };
        chain.push(item);
    }
    let line = format!(
        "time={} location={} chain={}\n",
        wechat_store::unix_seconds(),
        location,
        chain.join(" -> ")
    );
    if let Ok(mut file) = wechat_platform::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(&root.join("serve-diagnostics.log"))
    {
        if file
            .metadata()
            .map(|m| m.len() < 1_048_576)
            .unwrap_or(false)
        {
            let _ = file.write_all(line.as_bytes());
        }
    }
}
