//! Native serial I/O owns the stream throughout every asynchronous operation.
use async_trait::async_trait;
use dldtool_core::{DldError, Transport};
use std::{collections::VecDeque, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_serial::{SerialPort, SerialPortBuilderExt, SerialStream};

#[derive(Default)]
pub struct TokioSerialTransport {
    port: Option<SerialStream>,
    buffered: VecDeque<u8>,
}
impl TokioSerialTransport {
    pub fn new() -> Self {
        Self::default()
    }
    fn port(&mut self) -> Result<&mut SerialStream, DldError> {
        self.port
            .as_mut()
            .ok_or_else(|| DldError::Transport("serial port is closed".into()))
    }
}
fn serial_error(error: tokio_serial::Error) -> DldError {
    DldError::Transport(error.to_string())
}
#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    #[tokio::test]
    async fn pty_io_timeout_and_close() {
        let (mut peer, port) = SerialStream::pair().unwrap();
        let mut transport = TokioSerialTransport {
            port: Some(port),
            buffered: VecDeque::new(),
        };
        peer.write_all(&[1, 2]).await.unwrap();
        assert!(matches!(
            transport.read_exact(3, 5).await,
            Err(DldError::Timeout(_))
        ));
        peer.write_all(&[3]).await.unwrap();
        assert_eq!(transport.read_exact(3, 100).await.unwrap(), [1, 2, 3]);
        transport.write(&[4, 5]).await.unwrap();
        let mut received = [0; 2];
        tokio::time::timeout(Duration::from_secs(1), peer.read_exact(&mut received))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(received, [4, 5]);
        transport.set_baud_rate(115200).await.unwrap();
        transport.close().await.unwrap();
        transport.close().await.unwrap();
        assert!(transport.write(&[1]).await.is_err());
    }
}

#[async_trait]
impl Transport for TokioSerialTransport {
    async fn open(&mut self, path: &str, baud: u32) -> Result<(), DldError> {
        if self.port.is_some() || baud == 0 {
            return Err(DldError::Transport(
                "port already open or invalid baud".into(),
            ));
        }
        let open_with_baud = |rate: u32| {
            tokio_serial::new(path, rate)
                .data_bits(tokio_serial::DataBits::Eight)
                .parity(tokio_serial::Parity::None)
                .stop_bits(tokio_serial::StopBits::One)
                .flow_control(tokio_serial::FlowControl::None)
                .open_native_async()
        };
        let stream = match open_with_baud(baud) {
            Ok(port) => port,
            // On macOS, pseudo-terminals (/dev/ttys*) reject the IOSSIOSPEED ioctl with ENOTTY
            // when baud_rate > 0; retry with baud_rate = 0 so PTY integration tests work cleanly.
            Err(err)
                if cfg!(target_os = "macos") && err.to_string().contains("Not a typewriter") =>
            {
                open_with_baud(0).map_err(serial_error)?
            }
            Err(err) => return Err(serial_error(err)),
        };
        self.port = Some(stream);
        self.buffered.clear();
        Ok(())
    }
    async fn close(&mut self) -> Result<(), DldError> {
        self.port = None;
        self.buffered.clear();
        Ok(())
    }
    async fn write(&mut self, data: &[u8]) -> Result<(), DldError> {
        tokio::time::timeout(Duration::from_secs(30), self.port()?.write_all(data))
            .await
            .map_err(|_| DldError::Timeout(30_000))??;
        self.port()?.flush().await?;
        Ok(())
    }
    async fn read_exact(&mut self, len: usize, timeout_ms: u32) -> Result<Vec<u8>, DldError> {
        self.port()?;
        let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms.into());
        while self.buffered.len() < len {
            let mut buf = vec![0; (len - self.buffered.len()).min(4096)];
            let count = tokio::time::timeout_at(deadline, self.port()?.read(&mut buf))
                .await
                .map_err(|_| DldError::Timeout(timeout_ms))??;
            if count == 0 {
                return Err(DldError::Transport("serial port disconnected".into()));
            }
            self.buffered.extend(&buf[..count]);
        }
        Ok(self.buffered.drain(..len).collect())
    }
    async fn read(&mut self, len: usize, timeout_ms: u32) -> Result<Vec<u8>, DldError> {
        self.port()?;
        if !self.buffered.is_empty() {
            return Ok(self
                .buffered
                .drain(..len.min(self.buffered.len()))
                .collect());
        }
        if len == 0 {
            return Ok(vec![]);
        }
        let mut buf = vec![0; len];
        match tokio::time::timeout(
            Duration::from_millis(timeout_ms.into()),
            self.port()?.read(&mut buf),
        )
        .await
        {
            Err(_) => Ok(vec![]),
            Ok(Err(e)) => Err(e.into()),
            Ok(Ok(0)) => Err(DldError::Transport("serial port disconnected".into())),
            Ok(Ok(n)) => {
                buf.truncate(n);
                Ok(buf)
            }
        }
    }
    async fn set_baud_rate(&mut self, baud: u32) -> Result<(), DldError> {
        if baud == 0 {
            return Err(DldError::Transport("baud must be positive".into()));
        }
        match self.port()?.set_baud_rate(baud) {
            Ok(()) => Ok(()),
            Err(err)
                if cfg!(target_os = "macos") && err.to_string().contains("Not a typewriter") =>
            {
                Ok(())
            }
            Err(err) => Err(serial_error(err)),
        }
    }
    async fn flush_input(&mut self) -> Result<(), DldError> {
        self.buffered.clear();
        self.port()?
            .clear(tokio_serial::ClearBuffer::Input)
            .map_err(serial_error)
    }
    async fn set_rts(&mut self, value: bool) -> Result<(), DldError> {
        self.port()?
            .write_request_to_send(value)
            .map_err(serial_error)
    }
    async fn set_dtr(&mut self, value: bool) -> Result<(), DldError> {
        self.port()?
            .write_data_terminal_ready(value)
            .map_err(serial_error)
    }
    async fn delay_ms(&mut self, ms: u32) -> Result<(), DldError> {
        if ms > 0 {
            tokio::time::sleep(Duration::from_millis(ms.into())).await;
        }
        Ok(())
    }
}
