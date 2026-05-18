CREATE TABLE IF NOT EXISTS allocations (
  id                              BIGSERIAL PRIMARY KEY,
  event_rent_payer_pubkey         TEXT NOT NULL UNIQUE,
  event_rent_payer_secret         BYTEA NOT NULL,
  message_sent_event_data_pubkey  TEXT NOT NULL UNIQUE,
  message_sent_event_data_secret  BYTEA NOT NULL,
  payout_address                  TEXT,
  status                          TEXT NOT NULL,
  deposit_signature               TEXT,
  attestation                     BYTEA,
  destination_message             BYTEA,
  source_message                  BYTEA,
  reclaim_signature               TEXT,
  created_at                      BIGINT NOT NULL,
  updated_at                      BIGINT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_allocations_status ON allocations(status);
