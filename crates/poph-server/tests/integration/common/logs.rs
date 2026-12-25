use std::io;
use std::sync::{Arc, Mutex, OnceLock};

use tracing_subscriber::filter::{LevelFilter, filter_fn};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::prelude::*;

#[derive(Clone)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl io::Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Capture {
    type Writer = Capture;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

struct Buffers {
    info: Arc<Mutex<Vec<u8>>>,
    debug: Arc<Mutex<Vec<u8>>>,
    mcp: Arc<Mutex<Vec<u8>>>,
}

static BUFFERS: OnceLock<Buffers> = OnceLock::new();

fn buffers() -> &'static Buffers {
    BUFFERS.get_or_init(|| {
        let info = Arc::new(Mutex::new(Vec::new()));
        let debug = Arc::new(Mutex::new(Vec::new()));
        let mcp = Arc::new(Mutex::new(Vec::new()));
        let _ = tracing_subscriber::registry()
            .with(
                tracing_subscriber::fmt::layer()
                    .with_writer(Capture(Arc::clone(&info)))
                    .with_ansi(false)
                    .with_filter(LevelFilter::INFO),
            )
            .with(
                tracing_subscriber::fmt::layer()
                    .with_writer(Capture(Arc::clone(&debug)))
                    .with_ansi(false)
                    .with_filter(LevelFilter::DEBUG),
            )
            .with(
                tracing_subscriber::fmt::layer()
                    .with_writer(Capture(Arc::clone(&mcp)))
                    .with_ansi(false)
                    .with_filter(filter_fn(poph_server::mcp::allow_log_event)),
            )
            .try_init();
        Buffers { info, debug, mcp }
    })
}

pub fn captured_info() -> Arc<Mutex<Vec<u8>>> {
    Arc::clone(&buffers().info)
}

pub fn captured_debug() -> Arc<Mutex<Vec<u8>>> {
    Arc::clone(&buffers().debug)
}

pub fn captured_mcp() -> Arc<Mutex<Vec<u8>>> {
    Arc::clone(&buffers().mcp)
}
