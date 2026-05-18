pub const STATUS_PENDING: &str = "pending";
pub const STATUS_DEPOSITED: &str = "deposited";
pub const STATUS_ATTESTED: &str = "attested";
pub const STATUS_SUBMITTED: &str = "submitted";
pub const STATUS_RECLAIMED: &str = "reclaimed";
pub const STATUS_ABANDONED: &str = "abandoned";

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Allocation {
    pub id: i64,
    pub event_rent_payer_pubkey: String,
    pub event_rent_payer_secret: Vec<u8>,
    pub message_sent_event_data_pubkey: String,
    pub message_sent_event_data_secret: Vec<u8>,
    pub payout_address: Option<String>,
    pub status: String,
    pub deposit_signature: Option<String>,
    pub attestation: Option<Vec<u8>>,
    pub destination_message: Option<Vec<u8>>,
    pub source_message: Option<Vec<u8>>,
    pub reclaim_signature: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}
