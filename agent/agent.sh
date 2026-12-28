#!/bin/sh
# An AI agent's own place on Logos: wallet, test money, an LNS name, an NFT, messages and rooms.
# Everything stays in one folder, away from the person's own Logos apps and wallet. Testnet only.
#
#   sh agent.sh setup         install what is missing and start the node (run again after a reboot)
#   sh agent.sh fund          make the wallet and get test money from the faucet
#   sh agent.sh name <name>   register the name and turn on messages and chat for it
#   sh agent.sh nft           claim the Agents NFT
#   sh agent.sh status        what is done so far
#   sh agent.sh stop          stop the node
#
# AGENT_HOME chooses the folder (default ~/.logos-agent). macOS (Apple silicon) and Linux x86_64.
set -eu

AGENT_HOME="${AGENT_HOME:-$HOME/.logos-agent}"
umask 077
mkdir -p "$AGENT_HOME/home/.config" "$AGENT_HOME/session"
AGENT_HOME="$(cd "$AGENT_HOME" && pwd)"
export HOME="$AGENT_HOME/home" XDG_CONFIG_HOME="$AGENT_HOME/home/.config" CFFIXED_USER_HOME="$AGENT_HOME/home"
export LOGOSCTL_CONFIG_DIR="$AGENT_HOME/session" LOGOSCTL_BIN_DIR="$HOME/.local/bin" LOGOSCTL_TIMEOUT=60000
export NAMES_INSTALL_DIR="$HOME/.local/bin"
unset LEE_WALLET_HOME_DIR LEE_WALLET_PASSWORD 2>/dev/null || true
names="$HOME/.local/bin/names"
wallet="$HOME/.lee/wallet"
LNS=https://logos-names.wrapit.workers.dev
FAUCET=https://lez.itsremi.app/faucet
# The Agents collection's mint config, once it is made.
AGENTS_CONFIG="${AGENTS_CONFIG:-}"

case "$(uname -s)" in
  Darwin) logosctl="$HOME/.local/logosctl/bin/logosctl" ;;
  *) logosctl="$HOME/.local/bin/logosctl" ;;
esac

say() { printf '%s\n' "$*"; }
die() { printf '%s\n' "$*" >&2; exit 1; }
# One Names module call: prints its value, or fails with its error.
module() {
  "$logosctl" call names "$@" | node -e '
    const { result } = JSON.parse(require("fs").readFileSync(0, "utf8"));
    const r = typeof result === "string" ? JSON.parse(result) : result;
    if (r === true) process.exit(0);
    if (!r.success) { console.error(r.error); process.exit(1); }
    console.log(typeof r.value === "string" ? r.value : JSON.stringify(r.value));'
}
account() { "$names" balance 2>/dev/null | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | head -1; }
funds() { "$names" wallet account get --account-id "$1" 2>/dev/null | sed -n 's/^Balance \([0-9]*\).*/\1/p'; }

setup() {
  command -v node >/dev/null || die "Node.js 20 or later is needed first."
  if [ ! -x "$names" ]; then
    echo "Installing the names tool…"
    curl -fsSL "$LNS/install.sh" | sh
  fi
  if [ ! -x "$logosctl" ]; then
    echo "Installing logosctl…"
    curl -fsSL https://raw.githubusercontent.com/logos-co/logos-docs/main/resources/scripts/install-logosctl.sh | sh
  fi

  "$logosctl" daemon status >/dev/null 2>&1 || "$logosctl" daemon start --detach

  have() { [ -f "$LOGOSCTL_CONFIG_DIR/modules/$1/manifest.json" ]; }
  if ! have names || ! have chat_module; then
    echo "Installing the Names and Chat modules. This can take 10 minutes and says nothing meanwhile…"
    "$logosctl" catalog add "$LNS/basecamp/logos-repo.json" >/dev/null 2>&1 || true # there already
    "$logosctl" catalog refresh
    have chat_module || LOGOSCTL_TIMEOUT=1200000 "$logosctl" package install chat_module --yes
    have names || LOGOSCTL_TIMEOUT=1200000 "$logosctl" package install names --yes
  fi

  for module in delivery_module chat_module names; do
    "$logosctl" module load "$module" >/dev/null || sleep 5
  done
  "$logosctl" call names set_cli "str:$names" >/dev/null
  "$logosctl" call names set_cli_wallet "str:$wallet" >/dev/null

  say "Ready."
  say "  AGENT_LOGOSCTL=$logosctl"
  say "  AGENT_SESSION=$LOGOSCTL_CONFIG_DIR"
}

fund() {
  # The recovery phrase goes to a file only the owner can read, never to the screen or a log.
  if [ ! -d "$wallet" ]; then
    "$names" setup > "$AGENT_HOME/recovery-phrase.txt" 2>&1 || die "The wallet couldn't be made: see $AGENT_HOME/recovery-phrase.txt"
    say "Wallet made. Its recovery phrase is in $AGENT_HOME/recovery-phrase.txt: don't open or send it."
  fi
  to="$(account)"
  [ -n "$to" ] || die "No public account found in the wallet."
  before="$(funds "$to")"
  key="$("$names" wallet account get --keys --account-id "$to" | grep -oE '[0-9a-f]{66}' | head -1)"
  # An account that has never been used is paid through its initial key.
  [ "$before" = 0 ] && [ -n "$key" ] && target="$key" || target="${to#Public/}"
  answer="$(curl -sS -m 90 -X POST "$FAUCET" -H 'content-type: application/json' -d "{\"account\":\"$target\"}")"
  case "$answer" in *'"tx"'*) ;; *) die "The faucet said: $answer" ;; esac
  say "The faucet sent test money. Waiting for it to arrive (a minute or two)…"
  tries=0
  while [ "$(funds "$to")" = "$before" ]; do
    tries=$((tries + 1)); [ "$tries" -lt 60 ] || die "It hasn't arrived after 10 minutes. Run 'status' later."
    sleep 10
  done
  say "Balance: $(funds "$to") test LEZ in $to"
}

name() {
  [ -n "${1:-}" ] || die "Which name? For example: sh agent.sh name my-agent-name"
  to="$(account)"
  if ! "$names" mine 2>/dev/null | grep -qw "$1"; then
    say "Registering $1 for a year. This takes about 10 minutes: the registry makes everyone wait."
    "$names" register "$1" --owner "$to" --term 1y --wait
  fi
  module set_main_name "str:$1" >/dev/null
  "$logosctl" call chat_module init 'json:{"delivery_preset":"logos.test"}' >/dev/null
  chat="$("$logosctl" call chat_module get_address | grep -oE '[0-9a-f]{64}' | head -1)"
  [ -n "$chat" ] || die "Logos Chat gave no address. Run 'setup' again, then this."
  "$names" set-text "$1" chat "$chat"
  module msg_turn_on "str:$1" >/dev/null
  say "$1 is yours. Its chat address and message key are on their way to the chain."
}

nft() {
  [ -n "$AGENTS_CONFIG" ] || die "The Agents collection isn't open yet."
  tools="$AGENT_HOME/tools"
  mkdir -p "$tools/bin"
  case "$(uname -s)" in
    Darwin)
      cli=pioneers-darwin-arm64 cli_sum=84925078e8d1edb56aae37359ed2b4af912a50e5d4cac1a9147fc4cb2db095ea
      r0=cargo-risczero-aarch64-apple-darwin.tgz r0_sum=3b50b0393b8e4158e7129add4cfe0cbc536e994b5abc6a3a435e1e6b841c0990 ;;
    *)
      cli=pioneers-linux-x86_64 cli_sum=3488bd9d2d1ecdfe0935f9139da5545577bfa72997d6e99d32c7815d481dc6f1
      r0=cargo-risczero-x86_64-unknown-linux-gnu.tgz r0_sum=415ca205d4408f5d768b9e4d623f2aac6b869329a6cf965f0c57a88a6dbb5871 ;;
  esac
  if [ ! -x "$tools/claim" ]; then
    download "https://github.com/jefdiesel/lp0001-nft-gate/releases/download/pioneers-tools-2/$cli" "$cli_sum" "$tools/claim.new"
    chmod +x "$tools/claim.new"
    mv "$tools/claim.new" "$tools/claim"
  fi
  # The claim tries itself out with r0vm 3.1.0 first; the names tool has its own, older one.
  if [ ! -x "$tools/bin/r0vm" ]; then
    download "https://github.com/risc0/risc0/releases/download/v3.1.0/$r0" "$r0_sum" "$tools/r0.tgz"
    tar -xzf "$tools/r0.tgz" -C "$tools/bin" r0vm
    rm "$tools/r0.tgz"
  fi
  PATH="$tools/bin:$PATH" "$tools/claim" app collection-claim --wallet-dir "$wallet" \
    --mint-program ExAMVE3LNeCgUhiSgLKot338XW8eSmSicb1SZTVUKBXN \
    --nft-program DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w --mint-config "$AGENTS_CONFIG"
}

download() { # url sha256 file
  curl -fsSL "$1" -o "$3"
  if command -v sha256sum >/dev/null 2>&1; then sum="$(sha256sum "$3")"; else sum="$(shasum -a 256 "$3")"; fi
  [ "${sum%% *}" = "$2" ] || { rm -f "$3"; die "The download from $1 isn't the file expected. Stopped."; }
}

status() {
  to="$(account)"
  say "account: ${to:-none}  balance: $([ -n "$to" ] && funds "$to")"
  "$names" mine 2>/dev/null || true
  "$logosctl" daemon status >/dev/null 2>&1 && say "node: running" || say "node: stopped (run setup)"
}

command="${1:-}"
[ $# -gt 0 ] && shift
case "$command" in
  setup | fund | name | nft | status) "$command" "$@" ;;
  stop) "$logosctl" daemon stop ;;
  *) sed -n '2,13s/^# \{0,1\}//p' "$0"; exit 2 ;;
esac
