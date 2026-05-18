default:
    @just --list

build:
    cargo build --release

clippy:
    cargo clippy --all-targets --all-features -- -D warnings

format:
    cargo fmt

test:
    cargo test

# End-to-end happy-path test against a forked-mainnet surfpool validator.
# Requires `surfpool` on $PATH (install: curl -sL https://run.surfpool.run/ | bash).
e2e:
    cargo test --test happy_path -- --nocapture

run:
    cargo run --release

check:
    cargo check

# Cloudflare Worker deploy. Requires `wrangler` (npm i -g wrangler) and a
# logged-in account (`wrangler login`). First-time setup:
#   cp crates/solburn-worker/wrangler.example.toml crates/solburn-worker/wrangler.toml
#   wrangler d1 create solburn   # paste printed database_id into wrangler.toml
#   wrangler d1 migrations apply solburn --remote
# wrangler.toml is gitignored so the database_id stays local.
cf-deploy:
    cd crates/solburn-worker && wrangler deploy
