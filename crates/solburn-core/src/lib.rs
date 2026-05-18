//! Pure logic for solburn shared between the native daemon and the Cloudflare
//! Worker. No async runtime, no I/O — only types, transformations, and traits.

pub mod allocation;
pub mod cctp;
pub mod circle;
pub mod pipeline;
pub mod traits;

pub use allocation::{
    Allocation, STATUS_ABANDONED, STATUS_ATTESTED, STATUS_DEPOSITED, STATUS_PENDING,
    STATUS_RECLAIMED, STATUS_SUBMITTED,
};
pub use traits::{AccountData, Clock, HttpClient, RpcBackend, SignatureStatus, Storage, Wallet};
