use super::DldContext;
use crate::protocol::{CommState, burn_data_timeout_ms};
use crate::{DldError, ErrCode, MsgType, Packet, SerialMode, Transport};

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
        let mut first_sector_sent = false;
        while next < count || !pending.is_empty() {
            self.check_cancelled()?;
            // The BES RAM programmer uses a two-slot sector pipeline in both UART and USB modes.
            while pending.len() < 2 && next < count {
                self.check_cancelled()?;
                let offset = next * size;
                let chunk = &data[offset..offset.saturating_add(size).min(data.len())];
                let mut payload = (chunk.len() as u32).to_le_bytes().to_vec();
                payload.extend(crate::crc32(chunk).to_le_bytes());
                payload.extend((next as u16).to_le_bytes());
                payload.push(0);
                let frame = Packet::new_with_checksum_mode(
                    MsgType::EraseBurnData as u8,
                    0xC1u8.wrapping_add(next as u8),
                    &payload,
                    true,
                )?
                .to_bytes();
                self.transport.write(&frame).await?;
                self.transport.write(chunk).await?;
                if !first_sector_sent {
                    first_sector_sent = true;
                    // Match vendor delay_xfer_time (0x53e0) after the first sector so the
                    // target finishes erasing/burning sector 0 before sector 1 arrives.
                    if count > 1 {
                        let xfer_len = (frame.len() + chunk.len()) as u64;
                        let delay_ms = if self.serial_mode == SerialMode::Usb {
                            ((xfer_len * 60) / 32_768 + 1) as u32
                        } else if self.active_baud > 0 {
                            ((xfer_len * 921_600 * 600) / (32_768 * u64::from(self.active_baud))
                                + 3) as u32
                        } else {
                            603
                        };
                        self.transport.delay_ms(delay_ms.min(2_000)).await?;
                    }
                }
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
