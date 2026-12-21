//! Bounded byte-stream channels for device simulators, preserving unread fragments.
use async_trait::async_trait;
use dldtool_core::{DldError, Transport};
use std::{collections::VecDeque, time::Duration};
use tokio::sync::mpsc;

pub struct LoopbackTransport {
    tx: Option<mpsc::Sender<Vec<u8>>>,
    rx: mpsc::Receiver<Vec<u8>>,
    buffered: VecDeque<u8>,
    pub baud: u32,
    pub rts: bool,
    pub dtr: bool,
}
impl LoopbackTransport {
    pub fn pair() -> (Self, Self) {
        let (atx, arx) = mpsc::channel(32);
        let (btx, brx) = mpsc::channel(32);
        let make = |tx, rx| Self {
            tx: Some(tx),
            rx,
            buffered: VecDeque::new(),
            baud: 921600,
            rts: false,
            dtr: false,
        };
        (make(atx, brx), make(btx, arx))
    }
    fn connected(&self) -> Result<(), DldError> {
        if self.tx.is_none() {
            Err(DldError::Transport("loopback is closed".into()))
        } else {
            Ok(())
        }
    }
}
#[async_trait]
impl Transport for LoopbackTransport {
    async fn open(&mut self, _: &str, baud: u32) -> Result<(), DldError> {
        self.connected()?;
        self.set_baud_rate(baud).await
    }
    async fn close(&mut self) -> Result<(), DldError> {
        self.tx = None;
        self.rx.close();
        self.buffered.clear();
        Ok(())
    }
    async fn write(&mut self, bytes: &[u8]) -> Result<(), DldError> {
        self.connected()?;
        if bytes.is_empty() {
            return Ok(());
        }
        tokio::time::timeout(
            Duration::from_secs(30),
            self.tx.as_ref().unwrap().send(bytes.to_vec()),
        )
        .await
        .map_err(|_| DldError::Timeout(30_000))?
        .map_err(|_| DldError::Transport("peer closed".into()))
    }
    async fn read_exact(&mut self, len: usize, timeout_ms: u32) -> Result<Vec<u8>, DldError> {
        self.connected()?;
        let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms.into());
        while self.buffered.len() < len {
            let chunk = tokio::time::timeout_at(deadline, self.rx.recv())
                .await
                .map_err(|_| DldError::Timeout(timeout_ms))?
                .ok_or_else(|| DldError::Transport("peer closed".into()))?;
            self.buffered.extend(chunk);
        }
        Ok(self.buffered.drain(..len).collect())
    }
    async fn read(&mut self, len: usize, timeout_ms: u32) -> Result<Vec<u8>, DldError> {
        self.connected()?;
        if len == 0 {
            return Ok(vec![]);
        }
        if self.buffered.is_empty() {
            match self.read_exact(1, timeout_ms).await {
                Ok(byte) => self.buffered.extend(byte),
                Err(DldError::Timeout(_)) => return Ok(vec![]),
                Err(e) => return Err(e),
            }
        }
        Ok(self
            .buffered
            .drain(..len.min(self.buffered.len()))
            .collect())
    }
    async fn set_baud_rate(&mut self, baud: u32) -> Result<(), DldError> {
        self.connected()?;
        if baud == 0 {
            return Err(DldError::Transport("baud must be positive".into()));
        }
        self.baud = baud;
        Ok(())
    }
    async fn flush_input(&mut self) -> Result<(), DldError> {
        self.connected()?;
        self.buffered.clear();
        while self.rx.try_recv().is_ok() {}
        Ok(())
    }
    async fn set_rts(&mut self, value: bool) -> Result<(), DldError> {
        self.connected()?;
        self.rts = value;
        Ok(())
    }
    async fn set_dtr(&mut self, value: bool) -> Result<(), DldError> {
        self.connected()?;
        self.dtr = value;
        Ok(())
    }
    async fn delay_ms(&mut self, _: u32) -> Result<(), DldError> {
        self.connected()?;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn fragments_timeout_preservation_and_close() {
        let (mut a, mut b) = LoopbackTransport::pair();
        a.write(&[1, 2]).await.unwrap();
        assert!(matches!(
            b.read_exact(4, 1).await,
            Err(DldError::Timeout(_))
        ));
        a.write(&[3, 4, 5]).await.unwrap();
        assert_eq!(b.read_exact(4, 10).await.unwrap(), [1, 2, 3, 4]);
        assert_eq!(b.read(4, 10).await.unwrap(), [5]);
        assert_eq!(b.read(1, 1).await.unwrap(), []);
        a.close().await.unwrap();
        assert!(b.read_exact(1, 10).await.is_err());
        assert!(a.write(&[1]).await.is_err());
        a.close().await.unwrap();
    }
    #[tokio::test]
    async fn flush_and_signals() {
        let (mut a, mut b) = LoopbackTransport::pair();
        a.write(&[1, 2, 3]).await.unwrap();
        b.read_exact(1, 10).await.unwrap();
        b.flush_input().await.unwrap();
        assert!(b.read(1, 1).await.unwrap().is_empty());
        b.set_rts(true).await.unwrap();
        b.set_dtr(true).await.unwrap();
        b.set_baud_rate(2_000_000).await.unwrap();
        assert!(b.rts && b.dtr);
        assert_eq!(b.baud, 2_000_000);
    }
}
