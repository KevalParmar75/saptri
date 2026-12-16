use bytes_helper::Utf8LineBuffer;
use futures::StreamExt;
use saptri_core::{ResearchError, Result};
use tokio_util::sync::CancellationToken;

mod bytes_helper {
    pub struct Utf8LineBuffer {
        buf: Vec<u8>,
    }

    impl Utf8LineBuffer {
        pub fn new() -> Self {
            Self { buf: Vec::new() }
        }

        pub fn push_chunk(&mut self, chunk: &[u8]) -> Vec<String> {
            self.buf.extend_from_slice(chunk);
            let mut lines = Vec::new();
            while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
                let mut line_bytes: Vec<u8> = self.buf.drain(..=pos).collect();
                if line_bytes.ends_with(b"\n") {
                    line_bytes.pop();
                }
                if line_bytes.ends_with(b"\r") {
                    line_bytes.pop();
                }
                lines.push(String::from_utf8_lossy(&line_bytes).into_owned());
            }
            lines
        }

        pub fn flush_remaining(&mut self) -> Option<String> {
            if self.buf.is_empty() {
                None
            } else {
                let rem = std::mem::take(&mut self.buf);
                Some(String::from_utf8_lossy(&rem).trim_end_matches('\r').to_string())
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct SseFrame {
    pub event: Option<String>,
    pub data: String,
}

/// Reads an HTTP SSE response stream with cancellation support, invoking `on_frame`
/// for each complete SSE event.
pub async fn consume_sse_stream<F>(
    response: reqwest::Response,
    provider_id: &str,
    cancel: &CancellationToken,
    mut on_frame: F,
) -> Result<()>
where
    F: FnMut(SseFrame) -> Result<bool>,
{
    let mut stream = response.bytes_stream();
    let mut line_buf = Utf8LineBuffer::new();
    let mut current_event: Option<String> = None;
    let mut data_lines: Vec<String> = Vec::new();

    loop {
        let next_chunk = tokio::select! {
            _ = cancel.cancelled() => {
                return Err(ResearchError::Cancelled);
            }
            item = stream.next() => item,
        };

        match next_chunk {
            None => {
                if let Some(last_line) = line_buf.flush_remaining() {
                    if !last_line.is_empty() {
                        process_sse_line(&last_line, &mut current_event, &mut data_lines);
                    }
                }
                if !data_lines.is_empty() {
                    let frame = SseFrame {
                        event: current_event.take(),
                        data: data_lines.join("\n"),
                    };
                    data_lines.clear();
                    let _ = on_frame(frame)?;
                }
                break;
            }
            Some(Err(e)) => {
                return Err(ResearchError::Provider {
                    provider: provider_id.to_string(),
                    message: format!("stream read error: {e}"),
                    status: None,
                    retryable: true,
                });
            }
            Some(Ok(bytes)) => {
                for line in line_buf.push_chunk(&bytes) {
                    if line.is_empty() {
                        if !data_lines.is_empty() {
                            let frame = SseFrame {
                                event: current_event.take(),
                                data: data_lines.join("\n"),
                            };
                            data_lines.clear();
                            let keep_going = on_frame(frame)?;
                            if !keep_going {
                                return Ok(());
                            }
                        } else {
                            current_event = None;
                        }
                    } else {
                        process_sse_line(&line, &mut current_event, &mut data_lines);
                    }
                }
            }
        }
    }
    Ok(())
}

fn process_sse_line(
    line: &str,
    current_event: &mut Option<String>,
    data_lines: &mut Vec<String>,
) {
    if line.starts_with(':') {
        return;
    }
    if let Some(rest) = line.strip_prefix("event:") {
        *current_event = Some(rest.trim().to_string());
    } else if let Some(rest) = line.strip_prefix("data:") {
        data_lines.push(rest.trim_start().to_string());
    }
}
