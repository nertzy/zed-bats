#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: update-registry.sh --extension <id> --fork <owner/repo> --tag <vX.Y.Z> --sha <commit-sha> [options]

Opens a pull request on zed-industries/extensions updating an extension's
submodule commit and [id] version in extensions.toml through the GitHub REST
API, without cloning the registry repository.

Required:
  --extension <id>          Extension ID in extensions.toml (e.g. bats)
  --fork <owner/repo>       Writable fork of the registry (e.g. nertzy/extensions)
  --tag <vX.Y.Z>            Release tag (v followed by major.minor.patch)
  --sha <commit-sha>        40-character lowercase hex commit SHA for the tag

Options:
  --registry <owner/repo>   Upstream registry repo (default: zed-industries/extensions)
  --release-url <url>       Release notes URL included in the commit and PR body
  --dry-run                 Read upstream state and validate the update without writing
  -h, --help                Show this help and exit

Environment:
  GH_TOKEN                  GitHub token with push access to --fork and PR access to --registry

Exit codes:
  0  Pull request opened (or dry run succeeded)
  1  Invalid arguments, missing prerequisites, or GitHub API / validation failure
EOF
}

die() {
  printf 'update-registry.sh: %s\n' "$1" >&2
  exit 1
}

require_value() {
  if [[ "$2" -lt 2 || -z "${3-}" || "${3-}" == -* ]]; then
    printf 'update-registry.sh: missing value for %s\n\n' "$1" >&2
    usage >&2
    exit 1
  fi
}

extension=""
fork=""
tag=""
sha=""
registry="zed-industries/extensions"
release_url=""
dry_run=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    -h|--help)
      usage
      exit 0
      ;;
    --extension)
      require_value "$1" "$#" "${2-}"
      extension=$2
      shift 2
      ;;
    --fork)
      require_value "$1" "$#" "${2-}"
      fork=$2
      shift 2
      ;;
    --tag)
      require_value "$1" "$#" "${2-}"
      tag=$2
      shift 2
      ;;
    --sha)
      require_value "$1" "$#" "${2-}"
      sha=$2
      shift 2
      ;;
    --registry)
      require_value "$1" "$#" "${2-}"
      registry=$2
      shift 2
      ;;
    --release-url)
      require_value "$1" "$#" "${2-}"
      release_url=$2
      shift 2
      ;;
    --dry-run)
      dry_run=1
      shift
      ;;
    *)
      printf 'update-registry.sh: unknown argument: %s\n\n' "$1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

[[ -n "$extension" ]] || { usage >&2; die "missing required option --extension"; }
[[ -n "$fork" ]] || { usage >&2; die "missing required option --fork"; }
[[ -n "$tag" ]] || { usage >&2; die "missing required option --tag"; }
[[ -n "$sha" ]] || { usage >&2; die "missing required option --sha"; }

[[ "$extension" =~ ^[a-z0-9][a-z0-9_-]*$ ]] || die "invalid extension id: '$extension'"
[[ "$fork" =~ ^[^/]+/[^/]+$ ]] || die "invalid --fork (expected owner/repo): '$fork'"
[[ "$registry" =~ ^[^/]+/[^/]+$ ]] || die "invalid --registry (expected owner/repo): '$registry'"
[[ "$tag" =~ ^v([0-9]+\.[0-9]+\.[0-9]+)$ ]] || die "invalid --tag (expected vX.Y.Z): '$tag'"
version="${BASH_REMATCH[1]}"
[[ "$sha" =~ ^[0-9a-f]{40}$ ]] || die "invalid --sha (expected 40 lowercase hex chars): '$sha'"
if [[ -n "$release_url" ]]; then
  [[ "$release_url" =~ ^https?:// ]] || die "invalid --release-url (expected http(s) URL): '$release_url'"
fi

for cmd in gh jq awk; do
  command -v "$cmd" >/dev/null 2>&1 || die "required command not found: $cmd"
done

branch="${extension}-v${version}"
fork_owner="${fork%%/*}"
title="Update ${extension} to v${version}"
if [[ -n "$release_url" ]]; then
  body="Release notes:"$'\n\n'"${release_url}"
  commit_message="${title}"$'\n\n'"${body}"
else
  body=""
  commit_message="${title}"
fi

tmp_dir=$(mktemp -d)
trap 'rm -rf "$tmp_dir"' EXIT

default_branch=$(gh api "repos/${registry}" --jq '.default_branch')
[[ -n "$default_branch" ]] || die "could not determine default branch for ${registry}"

branch_json=$(gh api "repos/${registry}/branches/${default_branch}")
base_sha=$(jq -r '.commit.sha' <<<"$branch_json")
base_tree_sha=$(jq -r '.commit.commit.tree.sha' <<<"$branch_json")
[[ -n "$base_sha" && "$base_sha" != "null" ]] || die "could not read base commit SHA for ${registry}@${default_branch}"
[[ -n "$base_tree_sha" && "$base_tree_sha" != "null" ]] || die "could not read base tree SHA for ${registry}@${default_branch}"

old_toml="$tmp_dir/old.toml"
new_toml="$tmp_dir/new.toml"
meta_file="$tmp_dir/meta"

# Fetch raw bytes instead of base64 JSON so files larger than GitHub's 1 MB
# contents-API JSON limit still work without base64 decoding.
gh api -H 'Accept: application/vnd.github.raw+json' \
  "repos/${registry}/contents/extensions.toml?ref=${base_sha}" >"$old_toml"

# Portable POSIX awk (no gawk-only match() capture array) so this runs
# identically on both ubuntu-latest and macos-latest.
awk -v ext="$extension" -v new_version="$version" -v meta_file="$meta_file" '
BEGIN {
  target = "[" ext "]"
  in_section = 0
  found_section = 0
  submodule = ""
  old_version = ""
  version_count = 0
}
{
  line = $0
  cr = ""
  if (sub(/\r$/, "", line)) {
    cr = "\r"
  }
  if (line ~ /^\[[^]]+\][[:space:]]*$/) {
    header = line
    sub(/[[:space:]]*$/, "", header)
    in_section = (header == target)
    if (in_section) {
      found_section++
    }
    print $0
    next
  }
  if (in_section) {
    if (line ~ /^[[:space:]]*submodule[[:space:]]*=[[:space:]]*"[^"]+"[[:space:]]*$/) {
      val = line
      sub(/^[[:space:]]*submodule[[:space:]]*=[[:space:]]*"/, "", val)
      sub(/"[[:space:]]*$/, "", val)
      submodule = val
      print $0
      next
    }
    if (line ~ /^[[:space:]]*version[[:space:]]*=[[:space:]]*"[^"]+"[[:space:]]*$/) {
      val = line
      sub(/^[[:space:]]*version[[:space:]]*=[[:space:]]*"/, "", val)
      sub(/"[[:space:]]*$/, "", val)
      old_version = val
      version_count++
      prefix = line
      sub(/"[^"]+"[[:space:]]*$/, "", prefix)
      printf "%s\"%s\"%s\n", prefix, new_version, cr
      next
    }
  }
  print $0
}
END {
  printf "found_section=%d\nsubmodule=%s\nold_version=%s\nversion_count=%d\n",
    found_section, submodule, old_version, version_count > meta_file
}
' "$old_toml" >"$new_toml"

found_section=0
submodule_path=""
old_version=""
version_count=0
while IFS='=' read -r key val; do
  case "$key" in
    found_section) found_section=$val ;;
    submodule) submodule_path=$val ;;
    old_version) old_version=$val ;;
    version_count) version_count=$val ;;
  esac
done <"$meta_file"

[[ "$found_section" -eq 1 ]] || die "expected 1 [${extension}] section in extensions.toml, found ${found_section}"
[[ -n "$submodule_path" ]] || die "submodule entry not found under [${extension}] in extensions.toml"
[[ "$version_count" -eq 1 ]] || die "expected 1 version entry under [${extension}] in extensions.toml, found ${version_count}"
[[ "$old_version" != "$version" ]] || die "[${extension}] in ${registry} is already at version ${version}"

# Validate branch absence before any write so failed runs never leave orphaned
# branches on the fork.
branch_err="$tmp_dir/branch.err"
if gh api "repos/${fork}/git/ref/heads/${branch}" >/dev/null 2>"$branch_err"; then
  die "branch '${branch}' already exists on ${fork}; delete it first (unless a pull request is already open from it) and rerun"
fi
if ! grep -q 'HTTP 404' "$branch_err"; then
  cat "$branch_err" >&2
  die "failed to check whether branch '${branch}' exists on ${fork}"
fi

if [[ "$dry_run" -eq 1 ]]; then
  cat <<EOF
Dry run: no changes written.
  Registry:   ${registry} (${default_branch} @ ${base_sha})
  Fork:       ${fork} (new branch: ${branch})
  Submodule:  ${submodule_path} -> ${sha}
  Version:    ${old_version} -> ${version}
  PR title:   ${title}
EOF
  exit 0
fi

if [[ "$fork" != "$registry" ]]; then
  merge_err="$tmp_dir/merge.err"
  if ! gh api --method POST "repos/${fork}/merge-upstream" -f "branch=${default_branch}" >/dev/null 2>"$merge_err"; then
    if grep -q 'HTTP 409' "$merge_err"; then
      printf 'Warning: could not fast-forward %s (%s); continuing with upstream base %s.\n' \
        "$fork" "$default_branch" "$base_sha" >&2
    else
      cat "$merge_err" >&2
      die "failed to sync ${fork} (${default_branch}) with ${registry}"
    fi
  fi
fi

# Read extensions.toml via jq --rawfile and pipe into gh --input - instead of
# passing it as a CLI argument: extensions.toml is already ~118 KB, near
# Linux's 128 KB MAX_ARG_STRLEN limit.
tree_sha=$(
  jq -n \
    --arg base_tree "$base_tree_sha" \
    --arg submodule_path "$submodule_path" \
    --arg sha "$sha" \
    --rawfile content "$new_toml" \
    '{
      base_tree: $base_tree,
      tree: [
        {path: $submodule_path, mode: "160000", type: "commit", sha: $sha},
        {path: "extensions.toml", mode: "100644", type: "blob", content: $content}
      ]
    }' | gh api --method POST "repos/${fork}/git/trees" --input - --jq '.sha'
)
[[ -n "$tree_sha" && "$tree_sha" != "null" ]] || die "failed to create git tree on ${fork}"

commit_sha=$(
  jq -n \
    --arg message "$commit_message" \
    --arg tree "$tree_sha" \
    --arg parent "$base_sha" \
    '{message: $message, tree: $tree, parents: [$parent]}' \
  | gh api --method POST "repos/${fork}/git/commits" --input - --jq '.sha'
)
[[ -n "$commit_sha" && "$commit_sha" != "null" ]] || die "failed to create commit on ${fork}"

gh api --method POST "repos/${fork}/git/refs" \
  -f "ref=refs/heads/${branch}" \
  -f "sha=${commit_sha}" >/dev/null

pr_url=$(
  jq -n \
    --arg title "$title" \
    --arg body "$body" \
    --arg head "${fork_owner}:${branch}" \
    --arg base "$default_branch" \
    '{title: $title, body: $body, head: $head, base: $base}' \
  | gh api --method POST "repos/${registry}/pulls" --input - --jq '.html_url'
)
[[ -n "$pr_url" && "$pr_url" != "null" ]] || die "failed to open pull request on ${registry}"

printf '%s\n' "$pr_url"
