//! Sending a signed transaction and waiting for the network to confirm it.
use profito_solana::Rpc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TxFail {
    /// The transaction's blockhash expired (or the wait ran out) and it never landed. Nothing was spent.
    Expired,
    /// The network rejected it or it failed on chain (a failed transaction still pays the network fee, nothing else).
    Rejected(String),
    /// The node could not be reached.
    Net(String),
}
impl std::fmt::Display for TxFail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TxFail::Expired => write!(f, "The transaction expired without confirming (nothing was spent)"),
            TxFail::Rejected(e) => write!(f, "The network rejected the transaction: {e}"),
            TxFail::Net(e) => write!(f, "No connection to Solana: {e}"),
        }
    }
}

/// Sends `tx` and polls until it is confirmed, fails on chain, or expires. The same signed bytes are re-broadcast
/// every few polls (safe: a transaction can only land once). Returns when `confirmed` or `finalized`.
pub async fn send_and_confirm(rpc: &Rpc, tx: &[u8], last_valid_block_height: u64, timeout: Duration, poll: Duration) -> Result<String, TxFail> {
    let sig = rpc.send(tx).await.map_err(|e| match e {
        profito_solana::RpcError::Rpc { message, .. } => TxFail::Rejected(message),
        other => TxFail::Net(other.to_string()),
    })?;
    let start = Instant::now();
    let mut n = 0u32;
    loop {
        tokio::time::sleep(poll).await;
        n += 1;
        match rpc.signature_status(&sig).await {
            Ok(Some(st)) => {
                if let Some(err) = st.err {
                    return Err(TxFail::Rejected(err.to_string().chars().take(160).collect()));
                }
                if st.is_confirmed() {
                    return Ok(sig);
                }
            }
            Ok(None) => {}
            Err(_) => {} // a hiccup: keep polling until the deadline
        }
        if n.is_multiple_of(3) {
            let _ = rpc.send(tx).await;
        }
        let past_deadline = start.elapsed() >= timeout;
        let expired = last_valid_block_height > 0 && rpc.block_height().await.is_ok_and(|h| h > last_valid_block_height);
        if past_deadline || expired {
            // One last look: it may have landed between the polls.
            return match rpc.signature_status(&sig).await {
                Ok(Some(st)) if st.err.is_none() && st.is_confirmed() => Ok(sig),
                Ok(Some(st)) if st.err.is_some() => Err(TxFail::Rejected(st.err.map(|e| e.to_string()).unwrap_or_default())),
                _ => Err(TxFail::Expired),
            };
        }
    }
}
