#!/bin/bash
# Batch A round 6: new tests on 739fd9c2 (red), then with all fixes (green).
cd /d/own/saas/takewhale-core || exit 1
P=docs/reports/2026-12-23-fixes-proof/A
export CARGO_BUILD_JOBS=3
[ -z "$(git status --short -- crates book)" ] || { echo "crates not clean"; exit 1; }
git apply --check $P/round6.patch || exit 1
T="crates/takewhale-cli/tests/cli_fsck_test.rs crates/takewhale-cli/tests/cli_machine_w4_test.rs crates/takewhale-server/tests/access_rights_test.rs crates/takewhale-server/tests/e2e_encrypted_roundtrip.rs crates/takewhale-server/tests/server_data_safety_test.rs crates/takewhale-versioning/tests/chunk_delta_write_verify.rs"

run() {
  cargo test -p takewhale-server --test access_rights_test --test e2e_encrypted_roundtrip --test server_data_safety_test --no-fail-fast > $1 2>&1; echo "exit server $?" >> $1
  cargo test -p takewhale-versioning --test chunk_delta_write_verify --no-fail-fast >> $1 2>&1; echo "exit versioning $?" >> $1
  cargo test -p takewhale-cli --test cli_fsck_test --test cli_machine_w4_test --no-fail-fast >> $1 2>&1; echo "exit cli $?" >> $1
}
say() {
  echo "== $1"; date +%H:%M
  grep -E '^exit' $1
  grep -E '^error' $1 | sort -u | head -12 | cut -c1-160
  grep -cE '^test .* ok$' $1
  grep -E '^test .*FAILED$' $1 | sort -u
}

inc=""; for t in $T; do inc="$inc --include=$t"; done
git apply $inc $P/round6.patch || exit 1
run $P/red6.txt; say $P/red6.txt
git restore -- crates book
[ -z "$(git status --short -- crates book)" ] || { echo "restore incomplete"; git status --short -- crates book; exit 1; }
git apply $P/round6.patch || exit 1
run $P/green6.txt; say $P/green6.txt
