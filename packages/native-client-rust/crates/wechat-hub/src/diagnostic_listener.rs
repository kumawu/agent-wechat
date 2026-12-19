use std::{
    io::{self, Write},
    net::SocketAddr,
    path::PathBuf,
    pin::Pin,
    sync::{Arc, OnceLock},
    task::{Context, Poll},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpListener, TcpStream},
};

pub(crate) struct Listener {
    pub(crate) inner: TcpListener,
    pub(crate) root: Arc<PathBuf>,
}

pub(crate) fn enabled(root: &PathBuf) -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var_os("AGENT_WECHAT_SERVE_DIAGNOSTICS").as_deref()
            == Some(std::ffi::OsStr::new("1"))
            || root.join("serve-diagnostics.on").exists()
    })
}

fn record(root: &PathBuf, location: &str, error: &io::Error) {
    let mut options = std::fs::OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    if let Ok(mut file) = options.open(root.join("serve-diagnostics.log")) {
        if file
            .metadata()
            .map(|m| m.len() < 1_048_576)
            .unwrap_or(false)
        {
            let _ = writeln!(
                file,
                "time={} location={} chain=io:{:?}:os={:?}",
                wechat_store::unix_seconds(),
                location,
                error.kind(),
                error.raw_os_error()
            );
        }
    }
}

impl axum::serve::Listener for Listener {
    type Io = Stream;
    type Addr = SocketAddr;
    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            match self.inner.accept().await {
                Ok((inner, addr)) => {
                    return (
                        Stream {
                            inner,
                            root: self.root.clone(),
                        },
                        addr,
                    )
                }
                Err(error) => {
                    record(&self.root, "http:accept", &error);
                    if !matches!(
                        error.kind(),
                        io::ErrorKind::ConnectionRefused
                            | io::ErrorKind::ConnectionAborted
                            | io::ErrorKind::ConnectionReset
                    ) {
                        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                    }
                }
            }
        }
    }
    fn local_addr(&self) -> io::Result<Self::Addr> {
        self.inner.local_addr()
    }
}

pub(crate) struct Stream {
    inner: TcpStream,
    root: Arc<PathBuf>,
}
impl AsyncRead for Stream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let result = Pin::new(&mut self.inner).poll_read(cx, buf);
        if let Poll::Ready(Err(error)) = &result {
            record(&self.root, "http:read", error);
        }
        result
    }
}
impl AsyncWrite for Stream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.inner).poll_write(cx, buf);
        if let Poll::Ready(Err(error)) = &result {
            record(&self.root, "http:write", error);
        }
        result
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let result = Pin::new(&mut self.inner).poll_flush(cx);
        if let Poll::Ready(Err(error)) = &result {
            record(&self.root, "http:flush", error);
        }
        result
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let result = Pin::new(&mut self.inner).poll_shutdown(cx);
        if let Poll::Ready(Err(error)) = &result {
            record(&self.root, "http:shutdown", error);
        }
        result
    }
}
