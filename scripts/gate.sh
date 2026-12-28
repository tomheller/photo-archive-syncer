#!/usr/bin/env bash
# Everything that must pass before a change counts as good. CI runs it too.
# There is no `cargo fmt` check: this project's Rust is deliberately dense and not rustfmt-formatted.
set -euo pipefail
cd "$(dirname "$0")/.."

[ -d node_modules ] || npm ci
node scripts/set-version.mjs --check

# The web dispatcher is generated from commands.rs; a stale one would miss or wrongly expose a command.
python3 scripts/gen_web_dispatch.py
git diff --exit-code --stat -- src-tauri/src/web_dispatch.rs || { echo "web_dispatch.rs was stale: commit the regenerated file" >&2; exit 1; }

# The license notices are generated from the dependencies; a stale file would leave out what a new one requires.
python3 scripts/gen_notices.py
git diff --exit-code --stat -- static/THIRD-PARTY-NOTICES.txt || { echo "THIRD-PARTY-NOTICES.txt was stale: commit the regenerated file" >&2; exit 1; }

npm run check
npm test
npm run build
(cd src-tauri && cargo clippy --all-targets --locked -- -D warnings && cargo test --locked)
