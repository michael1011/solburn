CREATE TABLE IF NOT EXISTS allocations (
  id                              INTEGER PRIMARY KEY,
  event_rent_payer_pubkey         TEXT NOT NULL UNIQUE,
  event_rent_payer_secret         BLOB NOT NULL,
  message_sent_event_data_pubkey  TEXT NOT NULL UNIQUE,
  message_sent_event_data_secret  BLOB NOT NULL,
  payout_address                  TEXT,
  status                          TEXT NOT NULL,
  deposit_signature               TEXT,
  attestation                     BLOB,
  destination_message             BLOB,
  source_message                  BLOB,
  reclaim_signature               TEXT,
  created_at                      INTEGER NOT NULL,
  updated_at                      INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_allocations_status ON allocations(status);
