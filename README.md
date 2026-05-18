# solburn

solburn reclaims SOL rent left behind by CCTP V2 USDC sends on Solana.

CCTP V2 creates a `MessageSent` account for each source-chain send. That account
is rent funded, and Circle's `reclaim_event_account` instruction can close it
after the reclaim window expires. In the usual front-end flow the user's wallet
is the recorded rent payer, so reclaiming later requires the user to come back
and sign another transaction. Most users never do.

solburn changes the signer wiring. A client asks solburn for two one-use
keypairs, uses them in the normal `depositForBurn` transaction, and prefunds the
event rent payer with exactly the rent required for the `MessageSent` account.
solburn keeps the same ephemeral secrets, watches for the deposit and Circle
attestation, waits for the five-day CCTP V2 reclaim window, then submits the
reclaim and forwards the rent to the original deposit transaction fee payer.

solburn does not custody user USDC. Its operator wallet only pays transaction
fees for reclaim transactions.

## How It Works

For each allocation:

1. `POST /allocate` returns `X = event_rent_payer` and
   `Y = message_sent_event_data`.
2. The client builds one deposit transaction:
   - `SystemProgram.transfer(fee_payer -> X.pubkey, message_sent_rent)`
   - `depositForBurn(..., eventRentPayer = X.pubkey, messageSentEventData = Y.pubkey, ...)`
3. The client signs with the normal user signer plus `X` and `Y`.
4. solburn sees `Y` appear on-chain, records the deposit signature and fee payer,
   fetches the Circle attestation, waits five days, and submits:
   - `MessageTransmitterV2::reclaim_event_account`
   - `SystemProgram.transfer(X.pubkey -> original_fee_payer, reclaimed_lamports)`

The state machine is:

```text
pending -> deposited -> attested -> submitted -> reclaimed
                    \                         /
                     -------- retry ----------
```

Old `pending` allocations are marked `abandoned` after the configured timeout.

## Repository Layout

```text
crates/solburn-core/      runtime-independent state machine and CCTP helpers
crates/solburn-daemon/    native axum/tokio service with SQLite or Postgres
crates/solburn-worker/    Cloudflare Worker wrapper using D1 and Workers secrets
```

## Native Daemon

### Build

```sh
cargo build --release
```

The binary is `target/release/solburn`.

### Configure

Copy the example config and edit it:

```sh
cp solburn.example.toml solburn.toml
```

Minimal config:

```toml
[solana]
hot_wallet_path = "./hotwallet.json"
```

Full config:

```toml
[server]
http_port = 8080

[solana]
rpc_url = "https://api.mainnet-beta.solana.com"
hot_wallet_path = "./hotwallet.json"

[circle]
api_base = "https://iris-api.circle.com"

[storage]
database_url = "sqlite:solburn.db"

[worker]
poll_interval_secs = 30
abandon_after_secs = 3600
```

Fields:

| Field | Required | Default | Notes |
|---|---:|---|---|
| `solana.hot_wallet_path` | yes | none | Solana CLI keypair JSON file. Pays reclaim transaction fees only. |
| `solana.rpc_url` | no | `https://api.mainnet-beta.solana.com` | Use a real RPC provider in production. |
| `circle.api_base` | no | `https://iris-api.circle.com` | Use `https://iris-api-sandbox.circle.com` for devnet. |
| `storage.database_url` | no | `sqlite:solburn.db` | Supports `sqlite:...`, `sqlite::memory:`, `postgres://...`, and `postgresql://...`. |
| `server.http_port` | no | `8080` | The daemon binds `0.0.0.0:<port>`. |
| `worker.poll_interval_secs` | no | `30` | Worker tick interval. |
| `worker.abandon_after_secs` | no | `3600` | How long to keep unused allocations in `pending`. |

Generate an operator hot wallet:

```sh
solana-keygen new --no-bip39-passphrase -o ./hotwallet.json
```

Fund it with enough SOL to pay reclaim transaction fees. The reclaimed rent is
held by the ephemeral event rent payer accounts, not by this hot wallet.

### Run

```sh
cargo run --release -- --config ./solburn.toml
```

If `--config` is omitted, solburn reads `./solburn.toml`. Logs go to stdout.
Set `RUST_LOG` to override the default `info,solburn=debug` filter.

## Cloudflare Worker

The Worker build uses Cloudflare D1 for storage and Workers secrets for values
that must not be committed.

First-time setup:

```sh
cd crates/solburn-worker
npm ci
cp wrangler.example.toml wrangler.toml
wrangler d1 create solburn
wrangler d1 migrations apply solburn --remote
wrangler secret put HOT_WALLET_KEYPAIR
wrangler secret put SOLANA_RPC_URL
```

After `wrangler d1 create`, paste the generated `database_id` into
`wrangler.toml`. `wrangler.toml` is ignored by git.

`HOT_WALLET_KEYPAIR` must be the Solana CLI 64-byte JSON array. `SOLANA_RPC_URL`
should be a full provider URL, including any provider API key. Cloudflare IPs
are commonly blocked by public Solana RPC, so a provider endpoint is expected.

Deploy:

```sh
just cf-deploy
```

or:

```sh
cd crates/solburn-worker
wrangler deploy
```

The Worker scheduled trigger runs once per minute, which is Cloudflare's minimum
cron interval.

## HTTP API

### `POST /allocate`

Request body: empty or `{}`.

Response shape, with secret arrays truncated here for readability:

```json
{
  "allocation_id": 42,
  "event_rent_payer": {
    "pubkey": "<base58>",
    "secret": [0, 1, 2]
  },
  "message_sent_event_data": {
    "pubkey": "<base58>",
    "secret": [0, 1, 2]
  }
}
```

The real `secret` arrays contain 64 bytes. They are standard ed25519 keypair
bytes accepted by `solana_sdk::signature::Keypair::try_from(&[u8])` and
`@solana/web3.js` `Keypair.fromSecretKey`.

Returning these secrets is intentional. The keys are one-use CCTP helper
signers. They do not control user USDC. Their useful authority is limited to
being recorded as the rent payer and event-data signer for one deposit flow.

### `GET /health`

Returns `200 ok`.

## Client Integration Notes

The deposit transaction must include the prefund transfer before
`depositForBurn`, and `X` must be funded for the actual `MessageSent` account
size. Empty hook data is about 428 bytes, but integrations with hook data must
calculate rent for the larger message body.

The payout address is not supplied by the client. solburn reads the deposit
transaction fee payer, `account_keys[0]`, and sends reclaimed rent there.

CCTP V2 enforces a five-day reclaim window:

```text
MessageSent.created_at + 432000 seconds
```

Until that timestamp, reclaim attempts fail with the CCTP V2 window-not-expired
error. solburn keeps the allocation in `attested` until the window opens.

## Storage

The native daemon runs migrations automatically. The Worker uses the same SQLite
schema via D1 migrations.

Inspect recent native daemon rows:

```sh
sqlite3 solburn.db \
  'select id, status, payout_address, created_at, deposit_signature, reclaim_signature from allocations order by id desc limit 20;'
```

Statuses:

```text
pending | deposited | attested | submitted | reclaimed | abandoned
```

The database stores ephemeral keypair secrets for unreclaimed allocations. Treat
the database as sensitive operational data.

## Security Model

- Database leak: an attacker with allocation secrets can try to race solburn for
  pending reclaims. The loss is bounded to unreclaimed rent, not user USDC.
- Operator hot wallet leak: an attacker can drain the operator fee wallet. They
  cannot use it to move user funds or the already stranded rent in `X` accounts.
- RPC or Circle outage: the state machine pauses and resumes from storage on the
  next successful tick.

Keep these files private. They are ignored by git:

```text
solburn.toml
hotwallet.json
solburn.db
wrangler.toml
.wrangler/
```

## Development

Useful commands:

```sh
just check
just clippy
just format
```

Run unit and binary tests without the forked-validator happy path:

```sh
cargo test --workspace --lib --bins
```

Run the full suite, including the end-to-end happy path:

```sh
just test
```

The happy path needs `surfpool` on `PATH`. It runs against a forked-mainnet
surfpool validator and a local Circle mock so it can exercise the real CCTP V2
instruction flow.
