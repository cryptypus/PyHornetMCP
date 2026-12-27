use pyhornet_core::ipc::{IpcEnvelope, IPC_PROTOCOL_VERSION, MAX_IPC_FRAME_BYTES};
use pyhornet_core::{PyHornetError, Result};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// Encode an [`IpcEnvelope`] into a 4-byte little-endian length-prefixed JSON frame.
pub fn encode_envelope(envelope: &IpcEnvelope) -> Result<Vec<u8>> {
    if envelope.version != IPC_PROTOCOL_VERSION {
        return Err(PyHornetError::Ipc(format!(
            "unsupported IPC version {}",
            envelope.version
        )));
    }
    let payload = serde_json::to_vec(envelope)?;
    if payload.is_empty() || payload.len() > MAX_IPC_FRAME_BYTES {
        return Err(PyHornetError::Ipc(format!(
            "IPC payload size {} out of bounds (max {})",
            payload.len(),
            MAX_IPC_FRAME_BYTES
        )));
    }
    let mut frame = Vec::with_capacity(4 + payload.len());
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

/// Validate a 4-byte length header and deserialize the JSON envelope payload.
pub fn decode_envelope(payload: &[u8]) -> Result<IpcEnvelope> {
    if payload.is_empty() || payload.len() > MAX_IPC_FRAME_BYTES {
        return Err(PyHornetError::Ipc(format!(
            "invalid IPC payload length {}",
            payload.len()
        )));
    }
    let env: IpcEnvelope = serde_json::from_slice(payload)?;
    if env.version != IPC_PROTOCOL_VERSION {
        return Err(PyHornetError::Ipc(format!(
            "protocol version mismatch: got {}, expected {}",
            env.version, IPC_PROTOCOL_VERSION
        )));
    }
    Ok(env)
}

/// Write a framed [`IpcEnvelope`] onto an async stream.
pub async fn write_envelope<W: AsyncWrite + Unpin>(
    writer: &mut W,
    envelope: &IpcEnvelope,
) -> Result<()> {
    let frame = encode_envelope(envelope)?;
    writer.write_all(&frame).await?;
    writer.flush().await?;
    Ok(())
}

/// Read a framed [`IpcEnvelope`] from an async stream with strict size validation.
pub async fn read_envelope<R: AsyncRead + Unpin>(reader: &mut R) -> Result<IpcEnvelope> {
    let mut header = [0u8; 4];
    reader.read_exact(&mut header).await?;
    let len = u32::from_le_bytes(header) as usize;
    if len == 0 || len > MAX_IPC_FRAME_BYTES {
        return Err(PyHornetError::Ipc(format!(
            "incoming IPC frame length {len} exceeds maximum {MAX_IPC_FRAME_BYTES}"
        )));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).await?;
    decode_envelope(&buf)
}

/// Localhost-only ephemeral TCP IPC listener for managed Python agents.
pub struct LocalIpcServer {
    listener: TcpListener,
    port: u16,
}

impl LocalIpcServer {
    pub async fn bind_loopback() -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        Ok(Self { listener, port })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub async fn accept(&self) -> Result<TcpStream> {
        let (stream, _) = self.listener.accept().await?;
        Ok(stream)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyhornet_core::ipc::IpcMessageKind;
    use serde_json::json;

    #[test]
    fn encodes_and_decodes_envelope() {
        let env = IpcEnvelope::new(IpcMessageKind::Ping, json!({"ts": 123}));
        let frame = encode_envelope(&env).unwrap();
        let len = u32::from_le_bytes(frame[..4].try_into().unwrap()) as usize;
        assert_eq!(len, frame.len() - 4);
        let decoded = decode_envelope(&frame[4..]).unwrap();
        assert_eq!(decoded, env);
    }

    #[tokio::test]
    async fn roundtrips_over_loopback_tcp() {
        let server = LocalIpcServer::bind_loopback().await.unwrap();
        let port = server.port();

        let client_task = tokio::spawn(async move {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            let req = IpcEnvelope::new(IpcMessageKind::Ping, json!({"hello": "pyhornet"}));
            write_envelope(&mut stream, &req).await.unwrap();
            read_envelope(&mut stream).await.unwrap()
        });

        let mut server_stream = server.accept().await.unwrap();
        let incoming = read_envelope(&mut server_stream).await.unwrap();
        assert_eq!(incoming.kind, IpcMessageKind::Ping);
        let reply = IpcEnvelope::new(IpcMessageKind::Pong, json!({"ok": true}));
        write_envelope(&mut server_stream, &reply).await.unwrap();

        let got = client_task.await.unwrap();
        assert_eq!(got.kind, IpcMessageKind::Pong);
    }
}
