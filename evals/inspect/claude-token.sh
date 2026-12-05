#!/usr/bin/env bash
# Store the Claude subscription token the Claude Code panel runs on, once.
#
#   inspect/claude-token.sh            # sign in and paste the token
#   inspect/claude-token.sh --renew    # replace a stored token
#   printf '%s\n' "$TOKEN" | inspect/claude-token.sh   # store one you have
#
# The token goes to $CODECITE_CLAUDE_ENV (default
# ~/.config/codecite/claude.env) as CLAUDE_CODE_OAUTH_TOKEN=..., readable by
# you alone. panel.sh reads it from there when CLAUDE_CODE_OAUTH_TOKEN isn't
# set. It is read without echo and never printed.
set -euo pipefail

file="${CODECITE_CLAUDE_ENV:-$HOME/.config/codecite/claude.env}"
if [[ -s "$file" && "${1:-}" != --renew ]]; then
  echo "A token is already stored in $file; --renew replaces it."
  exit 0
fi

if [[ -t 0 ]]; then
  echo "Sign in when asked, then copy the token \`claude setup-token\` prints."
  claude setup-token
  read -rsp "Paste the token (it won't show): " token
  echo
else
  read -r token
fi
token="${token//[[:space:]]/}"
if [[ ! "$token" =~ ^sk-ant-oat[0-9]+-[A-Za-z0-9_-]+$ ]]; then
  echo "That isn't a Claude OAuth token (sk-ant-oat...); nothing was stored." >&2
  exit 1
fi

umask 077
mkdir -p "$(dirname "$file")"
tmp="$(mktemp "$file.XXXXXX")"
trap 'rm -f "$tmp"' EXIT
printf 'CLAUDE_CODE_OAUTH_TOKEN=%s\n' "$token" > "$tmp"
mv "$tmp" "$file"
trap - EXIT
echo "Stored in $file. panel.sh reads it from there."
