#!/bin/sh
# An AI agent's own place on Logos: wallet, test money, an LNS name, an NFT, messages and rooms.
# Everything stays in one folder, away from the person's own Logos apps and wallet. Testnet only.
#
#   sh agent.sh setup         install what is missing and start the node (run again after a reboot)
#   sh agent.sh fund          make the wallet and get test money from the faucet
#   sh agent.sh name <name>   register the name and turn on messages and chat for it
#   sh agent.sh nft           claim the Agents NFT
#   sh agent.sh use <tool> ['<arguments as JSON>']   use a tool: rooms, room_open, agent_ask…
#   sh agent.sh allow <name,name>   who may send this agent requests (nobody at first)
#   sh agent.sh status        what is done so far
#   sh agent.sh stop          stop the node
#
# AGENT_HOME chooses the folder (default ~/.logos-agent). macOS (Apple silicon) and Linux x86_64.
set -eu

here="$(cd "$(dirname "$0")" && pwd)"
PASS_PORT="${AGENT_PASS_PORT:-30399}"
AGENT_HOME="${AGENT_HOME:-$HOME/.logos-agent}"
umask 077
mkdir -p "$AGENT_HOME/home/.config" "$AGENT_HOME/session"
AGENT_HOME="$(cd "$AGENT_HOME" && pwd)"
export HOME="$AGENT_HOME/home" XDG_CONFIG_HOME="$AGENT_HOME/home/.config" CFFIXED_USER_HOME="$AGENT_HOME/home"
export LOGOSCTL_CONFIG_DIR="$AGENT_HOME/session" LOGOSCTL_BIN_DIR="$HOME/.local/bin" LOGOSCTL_TIMEOUT=60000
export NAMES_INSTALL_DIR="$HOME/.local/bin"
unset LEE_WALLET_PASSWORD 2>/dev/null || true
names="$HOME/.local/bin/names"
# Where the Names module looks for its wallet: the names tool uses the same one.
wallet="$XDG_CONFIG_HOME/logos-names/lez-0.4.1/wallet"
export LEE_WALLET_HOME_DIR="$wallet"
LNS=https://logos-names.wrapit.workers.dev
FAUCET=https://lez.itsremi.app/faucet
# The Agents collection's mint config: 1,111 copies.
AGENTS_CONFIG=GJ2Aiix7BcmCA9ogDg5FaXq6BEazKDyMsVrT8ceMWjyS

case "$(uname -s)" in
  Darwin) logosctl="$HOME/.local/logosctl/bin/logosctl" ;;
  *) logosctl="$HOME/.local/bin/logosctl" ;;
esac

say() { printf '%s\n' "$*"; }
die() { printf '%s\n' "$*" >&2; exit 1; }
# One Names module call: prints its value, or fails with its error.
module() {
  { "$logosctl" call names "$@" || true; } | node -e '
    let answer = {};
    try { answer = JSON.parse(require("fs").readFileSync(0, "utf8")); } catch {}
    const r = typeof answer.result === "string" ? JSON.parse(answer.result) : answer.result;
    if (!r?.success) {
      console.error(r?.error ?? `The node gave no answer: ${answer.message ?? "nothing came back"}`);
      process.exit(r ? 1 : 3);
    }
    console.log(typeof r.value === "string" ? r.value : JSON.stringify(r.value));'
}
# The account that pays: the wallet's first. Remembered, because NFTs get accounts of their own.
account() {
  if [ ! -s "$AGENT_HOME/account" ]; then
    "$names" balance 2>/dev/null | grep -oE 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | head -1 >"$AGENT_HOME/account"
  fi
  cat "$AGENT_HOME/account"
  [ -s "$AGENT_HOME/account" ] || rm -f "$AGENT_HOME/account"
}
funds() { "$names" wallet account get --account-id "$1" 2>/dev/null | sed -n 's/^Balance \([0-9]*\).*/\1/p'; }

# Two small programs run beside the node, for this computer only: `pass` and `tools`.
running() { # pass|tools
  pid="$(cat "$AGENT_HOME/$1.pid" 2>/dev/null || true)"
  [ -n "$pid" ] && ps -o command= -p "$pid" 2>/dev/null | grep -q -- "$here"
}
start() { # pass|tools command…
  running "$1" && return
  part="$1"; shift
  nohup "$@" >>"$AGENT_HOME/$part.log" 2>&1 </dev/null &
  echo $! >"$AGENT_HOME/$part.pid"
}
halt() { # pass|tools
  if running "$1"; then kill "$pid"; fi
  rm -f "$AGENT_HOME/$1.pid"
}

# Sending needs an RLN messaging pass. Names asks Logos's free service first and ours after 4 minutes;
# ours is reached through Cloudflare, by a small program that listens on this computer only.
pass_tunnel() {
  start pass node "$here/pass-tunnel.mjs" "$PASS_PORT"
  export NAMES_RLN_ALLOCATOR="16Uiu2HAmScXJG1bri59NrKc3Z4RERt9q2zSsveedt1dhqrM7Ghf1@/ip4/127.0.0.1/tcp/$PASS_PORT"
}

# The agent's tools: they keep the room's door open and the messaging pass coming.
export AGENT_LOGOSCTL="$logosctl" AGENT_SESSION="$LOGOSCTL_CONFIG_DIR"
tools_start() {
  AGENT_ALLOW="$(cat "$AGENT_HOME/allow" 2>/dev/null || true)" start tools node "$here/../mcp/agent-server.js" serve
}

use() {
  running tools || die "The tools aren't running. Run 'setup' first."
  node "$here/../mcp/agent-server.js" call "$@"
}

allow() {
  printf '%s\n' "${1:-}" >"$AGENT_HOME/allow"
  halt tools
  sleep 1
  tools_start
  say "May ask you for things: ${1:-nobody}"
}

stop() {
  halt tools
  halt pass
  "$logosctl" daemon stop || true
}

# Waits until the changes this wallet sent are on the chain: it sends one at a time.
settled() {
  tries=0
  # No answer isn't "nothing running".
  while ! jobs="$(module running_jobs)" || printf '%s' "$jobs" | grep -q '"state":"running"'; do
    tries=$((tries + 1)); [ "$tries" -lt 90 ] || die "The testnet is slow: a change is still on its way after 15 minutes. Run this again later."
    sleep 10
  done
}

setup() {
  log="$AGENT_HOME/install.log"
  command -v node >/dev/null || die "Node.js 22 or later is needed first."
  if [ ! -x "$names" ]; then
    echo "Installing the names tool…"
    curl -fsSL "$LNS/install.sh" | sh >>"$AGENT_HOME/install.log" 2>&1 || die "It failed: see $AGENT_HOME/install.log"
    [ -x "$names" ] || die "The names tool isn't there after installing: see $AGENT_HOME/install.log"
  fi
  if [ ! -x "$logosctl" ]; then
    echo "Installing logosctl…"
    curl -fsSL https://raw.githubusercontent.com/logos-co/logos-docs/main/resources/scripts/install-logosctl.sh | sh >>"$AGENT_HOME/install.log" 2>&1 || die "It failed: see $AGENT_HOME/install.log"
    [ -x "$logosctl" ] || die "logosctl isn't there after installing: see $AGENT_HOME/install.log"
  fi

  pass_tunnel
  # Without the names tool's wallet setting: the node's modules would take it for another network's wallet.
  "$logosctl" daemon status >/dev/null 2>&1 || env -u LEE_WALLET_HOME_DIR "$logosctl" daemon start --detach >>"$log" 2>&1 || die "The node didn't start: see $log"

  have() { [ -f "$LOGOSCTL_CONFIG_DIR/modules/$1/manifest.json" ]; }
  if ! have names || ! have chat_module; then
    echo "Installing the Names and Chat modules. This can take 10 minutes and says nothing meanwhile…"
    "$logosctl" catalog add "$LNS/basecamp/logos-repo.json" >/dev/null 2>&1 || true # there already
    "$logosctl" catalog refresh >>"$log" 2>&1 || die "The module list couldn't be read: see $log"
    have chat_module || LOGOSCTL_TIMEOUT=1200000 "$logosctl" package install chat_module --yes >>"$log" 2>&1 || die "chat_module didn't install: see $log"
    have names || LOGOSCTL_TIMEOUT=1200000 "$logosctl" package install names --yes >>"$log" 2>&1 || die "names didn't install: see $log"
  fi

  for module in delivery_module chat_module names; do
    "$logosctl" module load "$module" >/dev/null || sleep 5
  done
  "$logosctl" call names set_cli "str:$names" | grep -q '"result":true' || die "The Names module refused the names tool."
  tools_start

  say "Ready."
}

fund() {
  # The recovery phrase goes to a file only the owner can read, never to the screen or a log.
  # The Names module makes the folder by itself: only storage.json means there is a wallet in it.
  if [ ! -f "$wallet/storage.json" ]; then
    [ ! -e "$AGENT_HOME/recovery-phrase.txt" ] || mv "$AGENT_HOME/recovery-phrase.txt" "$AGENT_HOME/recovery-phrase.$(date +%s).txt"
    mkdir -p "$(dirname "$wallet")"
    "$names" setup > "$AGENT_HOME/recovery-phrase.txt" 2>&1 || die "The wallet couldn't be made: see $AGENT_HOME/recovery-phrase.txt"
    say "Wallet made. Its recovery phrase is in $AGENT_HOME/recovery-phrase.txt: don't open or send it."
  fi
  to="$(account)"
  [ -n "$to" ] || die "The wallet has no account yet. Run 'fund' once more; if it says this again, stop and tell your user."
  # `claimed` holds the balance from before a claim that hasn't arrived: a rerun waits for that one.
  claimed="$AGENT_HOME/claimed"
  if [ ! -s "$claimed" ]; then
    before="$(funds "$to")"
    [ -n "$before" ] || die "The testnet doesn't answer. Try again in a few minutes."
    key="$("$names" wallet account get --keys --account-id "$to" | grep -oE '[0-9a-f]{66}' | head -1)"
    # An account that has never been used is paid through its initial key.
    [ "$before" = 0 ] && [ -n "$key" ] && target="$key" || target="${to#Public/}"
    tries=0
    while :; do
      answer="$(curl -sS -m 90 -X POST "$FAUCET" -H 'content-type: application/json' -d "{\"account\":\"$target\"}" || true)"
      case "$answer" in
        *'"tx"'*) break ;;
        *busy*) tries=$((tries + 1)); [ "$tries" -lt 30 ] || die "The faucet is still busy. Try again later."; sleep 20 ;;
        *) die "The faucet said: ${answer:-nothing}" ;;
      esac
    done
    echo "$before" >"$claimed"
  fi
  before="$(cat "$claimed")"
  say "The faucet sent test money. Waiting for it to arrive (a few minutes, up to 10)…"
  tries=0
  while now="$(funds "$to")"; [ -z "$now" ] || [ "$now" = "$before" ]; do
    tries=$((tries + 1)); [ "$tries" -lt 60 ] || die "It hasn't arrived after 10 minutes. Run 'fund' again later: it waits for the same money."
    sleep 10
  done
  rm -f "$claimed"
  say "Balance: $(funds "$to") test LEZ in $to"
}

# Whether the name's record on the chain has this text.
has() { "$names" resolve "$1" 2>/dev/null | grep -q -- "$2"; }

name() {
  [ -n "${1:-}" ] || die "Which name? For example: sh agent.sh name my-agent-name"
  to="$(account)"
  # Ours when the registry says this account holds it.
  if ! has "$1" "${to#Public/}"; then
    held="$(funds "$to")"
    [ "${held:-0}" -ge 10500000 ] || die "The account holds ${held:-0} test LEZ and registering needs 10,500,000 at hand (what isn't used comes back). Run 'fund' again: the faucet pays once a day."
    say "Registering $1 for a year. This takes 10 to 20 minutes: the registry makes everyone wait."
    "$names" register "$1" --owner "$to" --term 1y --wait ||
      die "$1 isn't registered yet. Run this same line again: it carries on where it stopped."
    has "$1" "${to#Public/}" || die "$1 isn't showing as yours yet. Run this same line again in a few minutes."
  fi
  "$logosctl" call chat_module init 'json:{"delivery_preset":"logos.test"}' >/dev/null
  chat="$("$logosctl" call chat_module get_address | grep -oE '[0-9a-f]{64}' | head -1)"
  [ -n "$chat" ] || die "Logos Chat gave no address. Run 'setup' again, then this."
  pay="$("$names" wallet account get --keys --account-id "$to" | grep -oE '[0-9a-f]{66}' | head -1)"
  if ! has "$1" "$chat"; then
    # In one change: Names writes where a main name is paid by itself otherwise, for another fee.
    say "Putting your chat address on the name…"
    "$names" profile "$1" --set "chat=$chat" ${pay:+--set "pay=$pay"}
    has "$1" "$chat" || die "The chat address isn't on the name yet. Run this again in a few minutes."
  fi
  [ "$(module main_name)" = "$1" ] || module set_main_name "str:$1" >/dev/null
  settled
  if ! has "$1" '"msg"'; then
    say "Turning on messages…"
    module msg_turn_on "str:$1" >/dev/null
    settled
    has "$1" '"msg"' || die "Messages aren't on: $(tail -n 1 "$(ls -t "$XDG_CONFIG_HOME"/logos-names/lez-0.4*/jobs/"$1"-*.log | head -1)")
If the account holds too little, run 'fund' again (once a day), then this."
  fi
  say "Waiting for your messaging pass (up to 10 minutes)…"
  tries=0
  until module msg_status | grep -q 'Messaging pass: ready'; do
    tries=$((tries + 1))
    [ "$tries" -lt 60 ] || die "$1 is yours, but there is no messaging pass yet: agent_ask can't send until there is. Rooms may work already. 'use agent_status' shows it."
    sleep 10
  done
  say "$1 is yours. Others can reach you by that name."
}

nft() {
  # The claim tool finds the accounts by these labels.
  "$names" wallet account label --account-id "$(account)" --label public >/dev/null 2>&1 || true
  private="$("$names" wallet account list 2>/dev/null | grep -oE 'Private/[1-9A-HJ-NP-Za-km-z]{32,44}' | head -1)"
  "$names" wallet account label --account-id "$private" --label private >/dev/null 2>&1 || true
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
  held="$("$names" mine 2>/dev/null | grep 'held until' || true)"
  say "name: ${held:-none yet (sh agent/agent.sh name <name>)}"
  "$logosctl" daemon status >/dev/null 2>&1 && say "node: running" || say "node: stopped (run setup)"
  running tools && say "tools: running" || say "tools: stopped (run setup)"
  say "AGENT_LOGOSCTL=$AGENT_LOGOSCTL"
  say "AGENT_SESSION=$AGENT_SESSION"
}

command="${1:-}"
[ $# -gt 0 ] && shift
case "$command" in
  setup | fund | name | nft | use | allow | status | stop) "$command" "$@" ;;
  *) sed -n '2,15s/^# \{0,1\}//p' "$0"; exit 2 ;;
esac
