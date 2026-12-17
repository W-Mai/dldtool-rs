use super::DldContext;
use crate::protocol::{CommState, burn_data_timeout_ms};
use crate::{DldError, ErrCode, MsgType, Transport};

impl<T: Transport> DldContext<T> {
    pub(super) async fn burn_usb_window(
        &mut self,
        data: &[u8],
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<(), DldError> {
        let size = self.sector_size as usize;
        let count = data.len().div_ceil(size);
        let (mut next, mut completed, mut notifications) = (0usize, 0usize, 0usize);
        let mut pending = Vec::with_capacity(2);
        while next < count || !pending.is_empty() {
            self.check_cancelled()?;
            // The vendor USB serial path has two outstanding sector slots.
            while pending.len() < 2 && next < count {
                self.check_cancelled()?;
                let offset = next * size;
                let chunk = &data[offset..offset.saturating_add(size).min(data.len())];
                let mut payload = (chunk.len() as u32).to_le_bytes().to_vec();
                payload.extend(crate::crc32(chunk).to_le_bytes());
                payload.extend((next as u16).to_le_bytes());
                payload.push(0);
                self.write_frame(
                    MsgType::EraseBurnData,
                    0xC1u8.wrapping_add(next as u8),
                    &payload,
                )
                .await?;
                self.transport.write(chunk).await?;
                pending.push((next, false));
                next += 1;
            }
            let reply = self.recv_reply(burn_data_timeout_ms(size)).await?;
            if reply.msg_type == MsgType::Notif as u8 {
                notifications += 1;
                if notifications >= 32 {
                    return Err(DldError::Protocol("notification flood".into()));
                }
                continue;
            }
            notifications = 0;
            if reply.msg_type != MsgType::EraseBurnData as u8 {
                return Err(DldError::UnexpectedMessage {
                    state: self.comm_state as u8,
                    msg_type: reply.msg_type,
                    msg_len: reply.payload.len() as u8,
                });
            }
            let index =
                u16::from_le_bytes(Self::status(&reply, ErrCode::BurnOk)?.try_into().map_err(
                    |_| DldError::Protocol("USB burn ACK requires a sector index".into()),
                )?) as usize;
            let position = pending
                .iter()
                .position(|(pending, completed)| *pending == index && !completed)
                .ok_or_else(|| {
                    DldError::Protocol("USB burn ACK sector is not outstanding".into())
                })?;
            let expected = 0xC1u8.wrapping_add(index as u8);
            if reply.seq != expected {
                return Err(DldError::SeqMismatch {
                    expected,
                    got: reply.seq,
                });
            }
            pending[position].1 = true;
            // A later completion cannot move the window past an unfinished earlier sector.
            while pending.first().is_some_and(|(_, completed)| *completed) {
                pending.remove(0);
            }
            completed += size.min(data.len() - index * size);
            progress(completed, data.len());
        }
        self.check_cancelled()?;
        self.transition(CommState::CmdDone);
        Ok(())
    }
}
