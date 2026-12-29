#!/usr/bin/env bats
# Tests .github/scripts/update-registry.sh against a fake `gh` CLI on PATH.

setup() {
  root=$(cd "$BATS_TEST_DIRNAME/.." && pwd)
  script="$root/.github/scripts/update-registry.sh"

  fake_bin="$BATS_TEST_TMPDIR/bin"
  mock_dir="$BATS_TEST_TMPDIR/mock"
  mkdir -p "$fake_bin" "$mock_dir"

  export MOCK_DIR="$mock_dir"
  export MOCK_BRANCH_EXISTS="0"
  export MOCK_MERGE_STATUS="200"
  export PATH="$fake_bin:$PATH"

  cat >"$mock_dir/extensions.toml" <<'EOF'
[awk]
submodule = "extensions/awk"
version = "0.0.3"

[bats]
submodule = "extensions/bats"
version = "0.1.2"

[batsignal-theme]
submodule = "extensions/batsignal-theme"
version = "0.0.1"
EOF

  cat >"$fake_bin/gh" <<'SHIM'
#!/usr/bin/env bash
set -euo pipefail

[[ "${1:-}" == "api" ]] || { echo "unexpected gh subcommand: ${1:-}" >&2; exit 2; }
shift

method="GET"
jq_expr=""
input_stdin=0
endpoint=""
fields=()

while [[ $# -gt 0 ]]; do
  case "$1" in
    --method)
      method=$2
      shift 2
      ;;
    --jq)
      jq_expr=$2
      shift 2
      ;;
    -H)
      shift 2
      ;;
    -f)
      fields+=("$2")
      shift 2
      ;;
    --input)
      [[ "$2" == "-" ]] && input_stdin=1
      shift 2
      ;;
    *)
      endpoint=$1
      shift
      ;;
  esac
done

if [[ -f "$MOCK_DIR/calls.log" ]]; then
  call_num=$(($(wc -l <"$MOCK_DIR/calls.log") + 1))
else
  call_num=1
fi
printf '%s %s\n' "$method" "$endpoint" >>"$MOCK_DIR/calls.log"

if [[ "$input_stdin" -eq 1 ]]; then
  cat >"$MOCK_DIR/body_${call_num}.json"
elif [[ "${#fields[@]}" -gt 0 ]]; then
  printf '%s\n' "${fields[@]}" >"$MOCK_DIR/fields_${call_num}.txt"
fi

emit() {
  if [[ -n "$jq_expr" ]]; then
    jq -r "$jq_expr" <<<"$1"
  else
    printf '%s\n' "$1"
  fi
}

case "${method} ${endpoint}" in
  "GET repos/zed-industries/extensions")
    emit '{"default_branch":"main"}'
    ;;
  "GET repos/zed-industries/extensions/branches/main")
    emit '{"commit":{"sha":"1111111111111111111111111111111111111111","commit":{"tree":{"sha":"2222222222222222222222222222222222222222"}}}}'
    ;;
  "GET repos/zed-industries/extensions/contents/extensions.toml?ref=1111111111111111111111111111111111111111")
    cat "$MOCK_DIR/extensions.toml"
    ;;
  "GET repos/nertzy/extensions/git/ref/heads/"*)
    if [[ "${MOCK_BRANCH_EXISTS:-0}" == "1" ]]; then
      emit '{"ref":"refs/heads/bats-v0.1.3"}'
    elif [[ "${MOCK_BRANCH_EXISTS:-0}" == "500" ]]; then
      echo "gh: Internal Server Error (HTTP 500)" >&2
      exit 1
    else
      echo "gh: Not Found (HTTP 404)" >&2
      exit 1
    fi
    ;;
  "POST repos/nertzy/extensions/merge-upstream")
    case "${MOCK_MERGE_STATUS:-200}" in
      200) emit '{"message":"Successfully fetched and fast-forwarded"}' ;;
      409) echo "gh: Merge conflict (HTTP 409)" >&2; exit 1 ;;
      *) echo "gh: Server Error (HTTP ${MOCK_MERGE_STATUS})" >&2; exit 1 ;;
    esac
    ;;
  "POST repos/nertzy/extensions/git/trees")
    emit '{"sha":"3333333333333333333333333333333333333333"}'
    ;;
  "POST repos/nertzy/extensions/git/commits")
    emit '{"sha":"4444444444444444444444444444444444444444"}'
    ;;
  "POST repos/nertzy/extensions/git/refs")
    emit '{"ref":"refs/heads/bats-v0.1.3"}'
    ;;
  "POST repos/zed-industries/extensions/pulls")
    emit '{"html_url":"https://github.com/zed-industries/extensions/pull/9999"}'
    ;;
  *)
    echo "unexpected gh api call: ${method} ${endpoint}" >&2
    exit 1
    ;;
esac
SHIM
  chmod +x "$fake_bin/gh"
}

@test "prints usage to stdout on -h and --help" {
  run "$script" -h
  [ "$status" -eq 0 ]
  [[ "$output" == Usage:\ update-registry.sh* ]]

  run "$script" --help
  [ "$status" -eq 0 ]
  [[ "$output" == Usage:\ update-registry.sh* ]]
}

@test "rejects unknown flags with usage on stderr" {
  run "$script" --bogus
  [ "$status" -ne 0 ]
  [[ "$output" == *"unknown argument: --bogus"* ]]
  [[ "$output" == *"Usage: update-registry.sh"* ]]
}

@test "rejects invalid tag and sha before calling gh" {
  run "$script" --extension bats --fork nertzy/extensions --tag 0.1.3 --sha aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
  [ "$status" -ne 0 ]
  [[ "$output" == *"invalid --tag"* ]]
  [ ! -e "$MOCK_DIR/calls.log" ]

  run "$script" --extension bats --fork nertzy/extensions --tag v0.1.3-rc.1 --sha aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
  [ "$status" -ne 0 ]
  [[ "$output" == *"invalid --tag"* ]]
  [ ! -e "$MOCK_DIR/calls.log" ]

  run "$script" --extension bats --fork nertzy/extensions --tag v0.1.3 --sha not-a-sha
  [ "$status" -ne 0 ]
  [[ "$output" == *"invalid --sha"* ]]
  [ ! -e "$MOCK_DIR/calls.log" ]
}

@test "syncs fork, updates submodule and extensions.toml, and opens PR" {
  run "$script" \
    --extension bats \
    --fork nertzy/extensions \
    --tag v0.1.3 \
    --sha aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa \
    --release-url https://github.com/nertzy/zed-bats/releases/tag/v0.1.3
  [ "$status" -eq 0 ]
  [ "$output" = "https://github.com/zed-industries/extensions/pull/9999" ]

  # Verify exact API call order.
  expected_calls=$(cat <<'EOF'
GET repos/zed-industries/extensions
GET repos/zed-industries/extensions/branches/main
GET repos/zed-industries/extensions/contents/extensions.toml?ref=1111111111111111111111111111111111111111
GET repos/nertzy/extensions/git/ref/heads/bats-v0.1.3
POST repos/nertzy/extensions/merge-upstream
POST repos/nertzy/extensions/git/trees
POST repos/nertzy/extensions/git/commits
POST repos/nertzy/extensions/git/refs
POST repos/zed-industries/extensions/pulls
EOF
)
  [ "$(cat "$MOCK_DIR/calls.log")" = "$expected_calls" ]

  # Verify tree payload updates only [bats] and sets submodule SHA.
  [ "$(jq -r '.base_tree' "$MOCK_DIR/body_6.json")" = "2222222222222222222222222222222222222222" ]
  [ "$(jq -r '.tree[0] | "\(.path) \(.mode) \(.type) \(.sha)"' "$MOCK_DIR/body_6.json")" = "extensions/bats 160000 commit aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" ]
  [ "$(jq -r '.tree[1] | "\(.path) \(.mode) \(.type)"' "$MOCK_DIR/body_6.json")" = "extensions.toml 100644 blob" ]

  expected_toml=$(cat <<'EOF'
[awk]
submodule = "extensions/awk"
version = "0.0.3"

[bats]
submodule = "extensions/bats"
version = "0.1.3"

[batsignal-theme]
submodule = "extensions/batsignal-theme"
version = "0.0.1"
EOF
)
  [ "$(jq -r '.tree[1].content' "$MOCK_DIR/body_6.json")" = "$expected_toml" ]

  # Verify commit payload.
  [ "$(jq -r '.tree' "$MOCK_DIR/body_7.json")" = "3333333333333333333333333333333333333333" ]
  [ "$(jq -r '.parents[0]' "$MOCK_DIR/body_7.json")" = "1111111111111111111111111111111111111111" ]
  expected_msg=$'Update bats to v0.1.3\n\nRelease notes:\n\nhttps://github.com/nertzy/zed-bats/releases/tag/v0.1.3'
  [ "$(jq -r '.message' "$MOCK_DIR/body_7.json")" = "$expected_msg" ]

  # Verify ref creation fields.
  expected_ref=$'ref=refs/heads/bats-v0.1.3\nsha=4444444444444444444444444444444444444444'
  [ "$(cat "$MOCK_DIR/fields_8.txt")" = "$expected_ref" ]

  # Verify PR payload.
  [ "$(jq -r '.title' "$MOCK_DIR/body_9.json")" = "Update bats to v0.1.3" ]
  expected_body=$'Release notes:\n\nhttps://github.com/nertzy/zed-bats/releases/tag/v0.1.3'
  [ "$(jq -r '.body' "$MOCK_DIR/body_9.json")" = "$expected_body" ]
  [ "$(jq -r '.head' "$MOCK_DIR/body_9.json")" = "nertzy:bats-v0.1.3" ]
  [ "$(jq -r '.base' "$MOCK_DIR/body_9.json")" = "main" ]
}

@test "dry-run reads upstream state and makes zero write calls" {
  run "$script" \
    --dry-run \
    --extension bats \
    --fork nertzy/extensions \
    --tag v0.1.3 \
    --sha aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
  [ "$status" -eq 0 ]
  [[ "$output" == *"Dry run: no changes written."* ]]
  [[ "$output" == *"Version:    0.1.2 -> 0.1.3"* ]]
  ! grep -q '^POST ' "$MOCK_DIR/calls.log"
}

@test "fails before writing when branch already exists on fork" {
  export MOCK_BRANCH_EXISTS="1"
  run "$script" \
    --extension bats \
    --fork nertzy/extensions \
    --tag v0.1.3 \
    --sha aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
  [ "$status" -ne 0 ]
  [[ "$output" == *"branch 'bats-v0.1.3' already exists on nertzy/extensions"* ]]
  ! grep -q '^POST ' "$MOCK_DIR/calls.log"
}

@test "surfaces non-404 errors when checking branch existence" {
  export MOCK_BRANCH_EXISTS="500"
  run "$script" \
    --extension bats \
    --fork nertzy/extensions \
    --tag v0.1.3 \
    --sha aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
  [ "$status" -ne 0 ]
  [[ "$output" == *"HTTP 500"* ]]
  ! grep -q '^POST ' "$MOCK_DIR/calls.log"
}

@test "continues with warning when merge-upstream returns HTTP 409" {
  export MOCK_MERGE_STATUS="409"
  run "$script" \
    --extension bats \
    --fork nertzy/extensions \
    --tag v0.1.3 \
    --sha aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
  [ "$status" -eq 0 ]
  [[ "$output" == *"Warning: could not fast-forward nertzy/extensions"* ]]
  [[ "$output" == *"https://github.com/zed-industries/extensions/pull/9999"* ]]
}

@test "fails when merge-upstream returns a non-409 error" {
  export MOCK_MERGE_STATUS="500"
  run "$script" \
    --extension bats \
    --fork nertzy/extensions \
    --tag v0.1.3 \
    --sha aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
  [ "$status" -ne 0 ]
  [[ "$output" == *"failed to sync nertzy/extensions"* ]]
  ! grep -q 'git/trees' "$MOCK_DIR/calls.log"
}

@test "fails before writing when extension is already at target version" {
  run "$script" \
    --extension bats \
    --fork nertzy/extensions \
    --tag v0.1.2 \
    --sha aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
  [ "$status" -ne 0 ]
  [[ "$output" == *"already at version 0.1.2"* ]]
  ! grep -q '^POST ' "$MOCK_DIR/calls.log"
}

@test "fails before writing when extension section is missing" {
  run "$script" \
    --extension missing-ext \
    --fork nertzy/extensions \
    --tag v0.1.3 \
    --sha aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
  [ "$status" -ne 0 ]
  [[ "$output" == *"expected 1 [missing-ext] section"* ]]
  ! grep -q '^POST ' "$MOCK_DIR/calls.log"
}

@test "handles extensions.toml larger than Linux 128 KB MAX_ARG_STRLEN" {
  # Generate ~160 KB of entries around [bats] to prove the payload stays off argv.
  awk '
  BEGIN {
    for (i = 1; i <= 2500; i++) {
      printf "[ext-%04d]\nsubmodule = \"extensions/ext-%04d\"\nversion = \"0.1.0\"\n\n", i, i
    }
    print "[bats]"
    print "submodule = \"extensions/bats\""
    print "version = \"0.1.2\""
    print ""
  }
  ' >"$MOCK_DIR/extensions.toml"

  size=$(wc -c <"$MOCK_DIR/extensions.toml")
  [ "$size" -gt 140000 ]

  run "$script" \
    --extension bats \
    --fork nertzy/extensions \
    --tag v0.1.3 \
    --sha aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
  [ "$status" -eq 0 ]
  [ "$output" = "https://github.com/zed-industries/extensions/pull/9999" ]
  jq -r '.tree[1].content' "$MOCK_DIR/body_6.json" | grep -A2 '^\[bats\]$' | grep -q '^version = "0.1.3"$'
}

@test "rejects a following flag as a missing option value without API calls" {
  run "$script" \
    --extension bats \
    --fork nertzy/extensions \
    --tag v0.1.3 \
    --sha aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa \
    --release-url --dry-run
  [ "$status" -ne 0 ]
  [[ "$output" == *"missing value for --release-url"* ]]
  [ ! -e "$MOCK_DIR/calls.log" ]
}

@test "rejects non-http release URL without API calls" {
  run "$script" \
    --extension bats \
    --fork nertzy/extensions \
    --tag v0.1.3 \
    --sha aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa \
    --release-url "not-a-url"
  [ "$status" -ne 0 ]
  [[ "$output" == *"invalid --release-url"* ]]
  [ ! -e "$MOCK_DIR/calls.log" ]
}
