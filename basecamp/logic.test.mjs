// Checks the view's own logic (qml/logic.mjs, which qml/Main.qml imports), since the QML
// engine cannot run in CI. Run with: node basecamp/logic.test.mjs
import { nameNftOf, atLeast, someAmount, entryShown, amountRead, amountProblem, amountDigits, AMOUNT_MAX, CHAIN_AMOUNT_MAX, jobProblem, tokenToProblem, tokenSendProves, tokenShown, feeEstimate, feePaid, accountTitle, accountsShown, publisherLine, durationWords, keyShown, chainToProblem, stakeLines, rewardsLine, grouped, addDigits, walletAssets, subDigits, walletGroups, stakeTable, activityLine, activityFor, agoShown, readNote, chainKeyTitle, chainKeySub, chainUsable, chainLaterNote, deedCheckLine } from "./qml/logic.mjs";
import { readdirSync, readFileSync } from "node:fs";
import * as Logic from "./qml/logic.mjs";
import { SETTLE_CONSENT, settleNotOffered } from "./qml/logic.mjs";
import { cliOutdatedLine, replyKind, revealNext, revealLine, mergeCliStatus, requestTickKey, requestWarnings, tickStep, connectShort, appLabel, othersWaiting, normalizedReply, noWalletSaid, onNet, preTicked, sameNetAnswer, askAgainAfter, REVEAL_REFUSED_RETRY_MS } from "./qml/logic.mjs";
import { bridgeReply, claimStage, claimAccountProblem, claimBridge, claimJobFor, runningClaimJob, claimPhases, claimFailure, claimErrorTitle, claimInput, otherDeployment } from "./qml/logic.mjs";
import { noAccountLine, approveWhy } from "./qml/logic.mjs";
import { publicAccounts, decimalShown, bridgeNetStatus, bridgeNetRows, bridgeNetShown, publicIdProblem, NET_03, NET_04, mergedAccounts } from "./qml/logic.mjs";

let failures = 0;
const check = (label, got, want) => {
  const ok = JSON.stringify(got) === JSON.stringify(want);
  if (!ok) failures++;
  console.log((ok ? "ok   " : "FAIL ") + label + (ok ? "" : `\n   got  ${JSON.stringify(got)}\n   want ${JSON.stringify(want)}`));
};
// Balances and deposits are decimal text, past what a JS number holds exactly.
check("atLeast more digits", atLeast("10", "9"), true);
check("atLeast fewer digits", atLeast("9", "10"), false);
check("atLeast equal", atLeast("1000000", "1000000"), true);
check("atLeast leading zeros", [atLeast("007", "7"), atLeast("7", "008")], [true, false]);
check("atLeast past 2^53", atLeast("100000000000000000000", "99999999999999999999"), true);
check("atLeast just short", atLeast("99999999999999999998", "99999999999999999999"), false);
check("someAmount", ["1", "000", "0", "", null, undefined, "10"].map(someAmount), [true, false, false, false, false, false, true]);
// A long unbroken value (a key, a CID) is shortened in the middle; text and links are not.
check("entryShown key", entryShown("a".repeat(30) + "b".repeat(30)), "aaaaaaaaaaaa…bbbbbbbb");
check("entryShown short", entryShown("short value"), "short value");
check("entryShown sentence", entryShown("a bio that runs on for quite a while, longer than forty"), "a bio that runs on for quite a while, longer than forty");
check("entryShown link", entryShown("https://example.com/" + "x".repeat(40)), "https://example.com/" + "x".repeat(40));

// The Logos Blockchain: keys, durations and the stake, as chain_stake gives it.
const KEY = "66ecf4bccaa13e4e03c3d5c0e3ebecb945c51bbf815e92727a9a4efa6b39a81b";
check("durationWords", [30, 600, 113980, 400000].map(durationWords), ["30 s", "10 min", "31.7 h", "4.6 days"]);
check("keyShown", keyShown(KEY), "66ecf4bc…a81b");
check("grouped", [grouped("34002373886"), grouped(999), grouped("")], ["34,002,373,886", "999", ""]);

// A read the sequencer only partly answered, or a list kept from before, says so beside its
// value (cli-mine-stale-list-unmarked-during-outage, balance-accounts-zeroed-with-success-on-partial-failure).
check("readNote whole read", readNote({ success: true, value: [], error: null }), "");
check("readNote failure", readNote({ success: false, value: null, error: "could not reach the sequencer" }), "");
check("readNote no reply", [readNote(null), readNote(undefined)], ["", ""]);
check("readNote partial", readNote({ success: true, value: {}, partial: true, unread: ["Public/x"], warning: "The sequencer didn't give the balance of Public/CCVd…pKnk (it answered HTTP 503 instead of a reading), so its balance shows as unknown. Try again shortly." }),
  "The sequencer didn't give the balance of Public/CCVd…pKnk (it answered HTTP 503 instead of a reading), so its balance shows as unknown. Try again shortly.");
check("readNote stale", readNote({ success: true, value: [], stale: true, as_of: 1, warning: "Your names as read 3 min ago. The sequencer didn't answer." }), "Your names as read 3 min ago. The sequencer didn't answer.");
check("readNote stale without words", readNote({ success: true, value: [], stale: true }), "This may be out of date.");
check("chainTo good", [KEY, "0x" + KEY, "alice", "@Alice", "alice.lez"].map((t) => chainToProblem(t)), ["", "", "", "", ""]);
check("chainTo short key", chainToProblem(KEY.substr(0, 60)), "A Logos Blockchain key is 64 hex characters; that one has 60.");
// Deep review A4: Send goes to the key the plan showed, not the name read again.
{
  const { chainSendTo } = await import("./qml/logic.mjs");
  check("chainSendTo: the plan's key, else what was typed", [chainSendTo({ to: KEY, name: "alice" }, "alice"), chainSendTo(null, "alice"), chainSendTo({ to: "nope" }, KEY)], [KEY, "alice", KEY]);
  const qml = (await import("node:fs")).readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml: chainSend sends to Logic.chainSendTo(plan, …)", qml.includes('askLater("chain_send", [asked[0], Logic.chainSendTo(plan, asked[1]), asked[2], true]'), true);
}
check("chainTo empty", chainToProblem("  "), "Enter a key or a name.");
check("stakeLines one key", stakeLines({ staked: "34002373886", notes: 4538, keys: [KEY], epoch: 7, next_epoch_in_s: 113980 }), [
  "34,002,373,886 staked in 4538 notes on 66ecf4bc…a81b.",
  "Epoch 7; the next starts in about 31.7 h. New LOGOS join the stake at an epoch boundary, up to two epochs after they arrive.",
]);
check("stakeLines no epoch length", stakeLines({ staked: "0", notes: 0, keys: [], epoch: 7, next_epoch_in_s: null })[1], "Epoch 7. New LOGOS join the stake at an epoch boundary, up to two epochs after they arrive.");
check("rewardsLine", [rewardsLine({ vouchers: 0 }), rewardsLine({ vouchers: 2, claimable: "26280" }), rewardsLine({ vouchers: 1722, claimable: "65436", reward_per_voucher: "38" })], ["Nothing to claim. Each block your node leads earns a reward to claim here.", "26,280 to claim from 2 blocks your node led.", "65,436 to claim from 1722 blocks your node led. Each claim cashes one block's reward (38) and pays its own fee, which can be more than that."]);

// Every amount field reads amounts as the names CLI and the module do, from the same
// table (amount-comma-stripped-in-bridge-token-send: "1,5" was sent as 15).
const amounts = JSON.parse(readFileSync(new URL("../basecamp-module/rust-lib/src/amounts.json", import.meta.url), "utf8"));
const misread = amounts.accept.filter(([typed, want]) => JSON.stringify(amountRead(typed)) !== JSON.stringify({ digits: want, problem: "" }))
  .concat(amounts.refuse.filter(([typed, want]) => JSON.stringify(amountRead(typed)) !== JSON.stringify({ digits: "", problem: want })));
check("amounts.json read as the CLI and the module read it (" + (amounts.accept.length + amounts.refuse.length) + " cases)", misread, []);
check("amount null", amountRead(null), { digits: "", problem: "Enter an amount, such as 1,000." });
check("amount helpers", [amountDigits("1,000"), amountDigits("1,5"), amountProblem("1,000"), amountProblem("1,5")], ["1000", "", "", "1,5 isn't a whole number: commas go only between groups of three digits, such as 1,000."]);
check("amount Logos Blockchain max", [amountDigits("18,446,744,073,709,551,615", CHAIN_AMOUNT_MAX), amountProblem("18446744073709551616", CHAIN_AMOUNT_MAX)], ["18446744073709551615", "18446744073709551616 is more than an amount can be."]);
check("amount max", amountDigits(AMOUNT_MAX), AMOUNT_MAX);
const ok = (problem) => problem === "";
// transfer-failure-text-is-last-cause-line: a failed job told its last cause line.
const downLog = "Error: failed to read the account from the sequencer\n\nCaused by:\n    0: client error (Connect)\n    1: tcp connect error\n    2: Connection refused (os error 61)\n";
check("jobProblem", [jobProblem({ problem: "The payment didn't go through: boom", log_tail: downLog }, "x"), jobProblem({ log_tail: downLog }, "It didn't go through"), jobProblem({ log_tail: "killed\n" }, "It didn't go through"), jobProblem({}, "It didn't go through")],
  ["The payment didn't go through: boom", "It didn't go through: failed to read the account from the sequencer", "It didn't go through: killed", "It didn't go through: it stopped without saying why"]);
// The CLI's log and the module's problem carry the chain's own words: cleaned before they show.
check("jobProblem cleans what the CLI printed", [jobProblem({ log_tail: "Error: paid ‮eman​ x\n" }, "It didn't go through"), jobProblem({ problem: "Failed: ⁦a⁩\u0007" }, "x"), jobProblem({ log_tail: "last ‮line" }, "y")],
  ["It didn't go through: paid eman x", "Failed: a", "y: last line"]);
const id ="CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk";
check("tokenTo good", ["ada", "Jef.lez", "@ada", "Public/" + id, "Private/" + id].map((t) => ok(tokenToProblem(t))), [true, true, true, true, true]);
check("tokenTo bad", ["", id, "Public/nope", "Public/" + id + "/x", "a b", "$(id)"].map((t) => ok(tokenToProblem(t))), [false, false, false, false, false, false]);
check("tokenTo bare id says how", tokenToProblem(id).includes("Public/"), true);
check("tokenSendProves", [tokenSendProves(true, "Public/" + id), tokenSendProves(false, "Public/" + id), tokenSendProves(false, "ada"), tokenSendProves(false, "Private/" + id)], [true, false, true, true]);
check("tokenShown", [tokenShown("Demo"), tokenShown(""), tokenShown(null), tokenShown("  ")], ["Demo", "unnamed token", "unnamed token", "unnamed token"]);

// Qt's QML parser on Linux refuses `x.public` ("Expected token 'identifier'") and the whole
// app then fails to load, so reserved words are read as x["public"]. Strings are blanked
// first, so a word inside text doesn't count.
const reserved = /\.(public|private|protected|package|interface|implements|static|let|yield|enum|class|const|export|import|extends|super)\b/;
// Fees: what the quote and a finished job's `fee` say, as the app shows them.
const quote = { public_transfer: { about: "8000", at_most: "18000" }, private_transfer: { about: "1234567", at_most: "1234567" } };
check("feeEstimate public", feeEstimate(quote, false), "about 8,000 (at most 18,000 held while it runs)");
check("feeEstimate private, no headroom", feeEstimate(quote, true), "about 1,234,567");
check("feeEstimate private, headroom", feeEstimate({ private_transfer: { about: "5", at_most: "9" } }, true), "about 5 (at most 9 if fees climb before it lands)");
check("feeEstimate missing", [feeEstimate(null, false), feeEstimate({}, true), feeEstimate({ public_transfer: { about: "x", at_most: "1" } }, false)], ["", "", ""]);
check("feePaid", [feePaid({ paid: "7950" }), feePaid({ paid: null }), feePaid(null)], ["Fee paid: 7,950.", "", ""]);
// Accounts: private first, each kind's default leading it.
const rows = [
  { account: "Public/a", kind: "public", label: null, default: false },
  { account: "Private/b", kind: "private", label: "Savings", default: false },
  { account: "Public/c", kind: "public", label: "Main", default: true },
  { account: "Private/d", kind: "private", label: " ", default: true },
];
check("accountsShown order", accountsShown(rows).map((r) => r.account), ["Private/d", "Private/b", "Public/c", "Public/a"]);
// Nicknames never title an account: only a registered name does (walletGroups).
check("accountTitle", rows.map(accountTitle), ["Public account", "Private account", "Public account", "Private account"]);
check("accountsShown not a list", accountsShown(null), []);
// The approval sheet's publisher line (the Program Registry's verify_app).
check("publisher verified", publisherLine({ status: "verified", publisher: "forumer" }), { text: "forumer ✓ verified publisher", tone: "good" });
// S-4: normalize answers plain text; a busy answer is never a name ("[object Object]").
check("normalize replies", ["jef", "", JSON.stringify({ success: false, busy: true, value: null, error: "The wallet is busy; still working." }), undefined, "Module not connected", "{\"error\":\"timeout\"}"].map((r) => { const a = normalizedReply(r); return a.kind + ":" + a.value; }),
  ["ok:jef", "ok:", "busy:null", "busy:null", "missing:null", "busy:null"]);
// Busy (not taken) is told apart from no answer (may have been taken).
check("busy not taken vs no answer", [JSON.stringify({ success: false, busy: true, value: null, error: "The wallet is busy; still working." }), "{\"error\":\"timeout\"}", undefined].map((r) => replyKind(r).kind + ":" + (replyKind(r).notTaken === true)),
  ["busy:true", "busy:false", "busy:false"]);
// Welcome only when the module says there is no wallet; a wallet with no name reaches the Wallet.
check("no wallet said", [null, undefined, {}, { wallet: true, public: "A" }, { wallet: true }, { wallet: false }, { wallet: false, old_wallet: true }].map(noWalletSaid),
  [false, false, false, false, false, true, true]);
// S-A: a public account read on LEZ 0.3 is never carried into a LEZ 0.4 answer, which can't read its own.
check("cli status across networks", mergeCliStatus(onNet({ wallet: true, public: "Public/A03" }, "0.3"), onNet({ wallet: true, public: null }, "0.4"))["public"], null);
{
  // A late answer: asked on LEZ 0.4, the person switched to LEZ 0.3, then the 0.4 answer arrives.
  let shown = null, net = "0.4";
  const askedOn = net;
  const done = (value) => { if (sameNetAnswer(askedOn, net)) shown = value; };
  net = "0.3";
  done({ wallet: true, public: "Public/A04" });
  check("late answer after a switch is dropped", shown, null);
  check("an answer on the same network is shown", sameNetAnswer("0.3", "0.3"), true);
}
{
  // One account that can pay or sign: ticked, so the sheet doesn't wait on a choice that isn't one
  // (headless matrix, 2026-12-14). Access, private and compact-sheet kinds still tick nothing new.
  const only = [{ account: "Public/A", account_kind: "public", pays: true }];
  const two = [{ account: "Public/A", pays: true }, { account: "Private/P", pays: true }];
  check("single paying account pre-ticked", [
    preTicked({ kind: "transfer", choices: only }, false),
    preTicked({ kind: "calls", choices: only }, false),
    preTicked({ kind: "call", choices: only }, false),
    preTicked({ kind: "set_text", choices: only }, false),
    preTicked({ kind: "transfer", choices: two }, false),
    preTicked({ kind: "transfer", choices: [] }, false),
    preTicked({ kind: "transfer", choices: only, checking: true }, false),
    preTicked({ kind: "transfer", choices: only }, true),
    preTicked({ kind: "connect", choices: only }, false),
    preTicked({ kind: "private_call", choices: [{ account: "Private/P" }] }, false),
    preTicked({ kind: "secret", choices: [{ account: "Private/P" }] }, false),
    preTicked({ kind: "relayed_call", choices: only }, false),
    preTicked({ kind: "call", account_hint: "Public/Z", choices: only }, false),
  ], [["Public/A"], ["Public/A"], ["Public/A"], ["Public/A"], ["Public/A"], [], [], [], [], [], [], [], []]);
  // Several accounts offered (the module's wallet_choices: main public and private set to pay, the
  // other public accounts sign only): the main public account starts ticked, the person may pick
  // another; never a private one (Jef, 2026-12-15: "should be default, let me choose").
  const wallet = [
    { account: "Public/MAIN", account_kind: "public", pays: true, label: "Names wallet, main public account" },
    { account: "Private/P", account_kind: "private", pays: true, label: "Names wallet, private account" },
    { account: "Public/X", account_kind: "public", pays: false, label: "Names wallet, public account" },
    { account: "Public/Y", account_kind: "public", pays: false, label: "Names wallet, public account" },
  ];
  const privateOnly = [{ account: "Private/P", account_kind: "private", pays: true }, { account: "Public/X", account_kind: "public", pays: false }];
  check("several accounts: the main public one is ticked for a payment or a call", [
    preTicked({ kind: "calls", choices: wallet }, false),
    preTicked({ kind: "call", choices: wallet }, false),
    preTicked({ kind: "transfer", choices: wallet }, false),
    preTicked({ kind: "set_text", choices: wallet }, false),
    preTicked({ kind: "calls", choices: privateOnly }, false),
    preTicked({ kind: "connect", choices: wallet }, false),
    preTicked({ kind: "calls", choices: wallet, checking: true }, false),
    preTicked({ kind: "calls", choices: wallet }, true),
    preTicked({ kind: "calls", account: "Public/Y", choices: wallet }, false),
  ], [["Public/MAIN"], ["Public/MAIN"], ["Public/MAIN"], ["Public/MAIN"], [], [], [], [], ["Public/Y"]]);
  check("no account: a wallet with accounts but none set to pay is told how to set one",
    [noAccountLine("transfer", true), noAccountLine("transfer", false), noAccountLine("calls", true), noAccountLine("connect", true)],
    ["No account is set to pay from yet. Pick the account to pay from: Settings > Accounts > Pay from this.",
     "Your wallet has no accounts yet. Create your wallet first (Create my wallet).",
     "No account can sign this yet. Your wallet's public accounts are being read; if none shows, create your wallet first (Create my wallet).",
     "Your wallet has no accounts yet. Create your wallet first (Create my wallet)."]);
  check("Approve's hint with nothing offered points at that line, not at a choice",
    [approveWhy({ request: { kind: "transfer", choices: [] }, chosen: [] }), approveWhy({ request: { kind: "transfer", choices: only }, chosen: [] })],
    ["No account can be used for it yet (see above).", "Choose the account above."]);
  const main = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("the sheet's no-account line comes from noAccountLine", /Logic\.noAccountLine\(sheetBody\.kind, root\.cliStatus !== null && !!root\.cliStatus\.wallet\)/.test(main), true);
  check("Settings has the Pay from this button the line names", /"Pay from this"/.test(main) && /Part \{ text: "Accounts" \}/.test(main), true);
}
check("cli status same network", mergeCliStatus(onNet({ wallet: true, public: "Public/A04" }, "0.4"), onNet({ wallet: true, public: null }, "0.4"))["public"], "Public/A04");
{
  const one = [{ account: "Public/A", granted: true }, { account: "Public/B", granted: false }];
  const two = [{ account: "Public/A", granted: true }, { account: "Public/B", granted: true }];
  check("pre-ticks", [
    preTicked({ kind: "programs", choices: one }, false),
    preTicked({ kind: "programs", choices: two }, false),
    preTicked({ kind: "token_source", choices: two }, false),
    preTicked({ kind: "programs", choices: one, checking: true }, false),
    preTicked({ kind: "programs", choices: one }, true),
    preTicked({ kind: "connect", choices: [{ account: "Public/B", granted: false }] }, false),
    preTicked({ kind: "connect", choices: one, checking: true }, false),
    preTicked({ kind: "transfer", account: "Public/B", choices: two }, false),
    preTicked({ kind: "transfer", choices: one }, false),
  ], [["Public/A"], [], [], [], [], [], [], ["Public/B"], []]);
}
{
  // The 0.4 card: the wallet's own account first with Copy; a LEZ 0.3 one view only, no Copy; one
  // the 0.4 wallet also holds (a restored phrase) once, as its own.
  const A04 = "Public/" + "A".repeat(43), B03 = "Public/" + "B".repeat(43), C = "Public/" + "C".repeat(43);
  const read = { accounts: [{ account: B03, found: true, native: "5" }, { account: C, found: true, native: "7" }, { account: A04, found: false }] };
  const rows = bridgeNetRows(read, [A04, C]);
  check("0.4 card order", rows.map((r) => r.account), [C, A04, B03]);
  check("0.4 card copy", rows.map((r) => r.copyable), [true, true, false]);
  check("0.4 card view only title", rows[2].title.startsWith("LEZ 0.3 account ") && rows[2].title.endsWith("view only: your LEZ 0.4 wallet can't sign for it"), true);
  check("0.4 card own once", rows.filter((r) => r.account === C).length, 1);
  check("0.4 card no wallet yet: all view only", bridgeNetRows(read, []).map((r) => r.viewOnly), [true, true, true]);
  check("0.3 card unchanged", bridgeNetRows(read).map((r) => r.copyable), [true, true, true]);
}
{
  // SF-A: a refused reveal (alice's commitment never landed) doesn't block bob's behind it.
  const pending = [{ name: "alice", ready_at: 1000 }, { name: "bob", ready_at: 1000 }];
  check("first due", revealNext(pending, 5000, 0, 200000, {}).name, "alice");
  const refused = { alice: 5000 + REVEAL_REFUSED_RETRY_MS };
  check("refused one waits, the next goes", revealNext(pending, 5000, 0, 200000, refused).name, "bob");
  check("asked again after its wait", revealNext(pending, 5001 + REVEAL_REFUSED_RETRY_MS, 0, 200000, refused).name, "alice");
  // SF-D: a busy or unanswered `mine` is asked again; a refusal isn't.
  check("mine asked again", ["busy", "none", "refused"].map((m) => askAgainAfter(m, "busy", "none")), [true, true, false]);
}
{
  // Claim a bridge deposit: the lez_bridge module's replies (Basecamp 0.3.2 encodes them twice).
  const twice = (v) => JSON.stringify(JSON.stringify(v));
  check("bridge reply ok", bridgeReply(twice({ success: true, value: { a: 1 }, error: null })), { ok: true, value: { a: 1 } });
  check("bridge reply error", bridgeReply(twice({ success: false, value: null, error: "no" })).kind, "error");
  check("bridge reply kinds", ["{\"error\":\"timeout\"}", "{\"error\":\"Module not connected\"}", "{\"error\":\"Method not found\"}", "", undefined].map((r) => bridgeReply(r).kind),
    ["busy", "starting", "missing", "busy", "busy"]);
  // Review finding 4: the module's error words are classified raw, then cleaned and cut.
  check("bridge reply error cleaned", bridgeReply(twice({ success: false, value: null, error: "no\u202E <b>way</b>" })).error, "no bway/b");
  check("bridge reply missing, cleaned and still missing", ((r) => [r.kind, r.error])(bridgeReply(JSON.stringify({ error: "Method not found\u200B<i>" + "y".repeat(500) }))), ["missing", "Method not foundi" + "y".repeat(282) + "…"]);
  const V2 = "JECKBkvoc2e3dC18Wm6zZJEC2BGMwUwLsdZiQzYTnUx7", V3 = "4eaeK3yiqATXhpCEYEFMMtjUn1bS7HLxPwfrH31mXCvr";
  const labels = [[V2, "bridge v2"], [V3, "bridge v3"]];
  const ok = { ok: true, id: "rc-1", deposit: { account: "Public/A", leaf_index: 7, leaves: 9, amount_text: "0.1 ETH" }, call: { program: V3 }, checks: [] };
  // Every stage the screen has.
  check("stages", [
    claimStage({ missing: true }),
    claimStage({}),
    claimStage({ checking: true }),
    claimStage({ check: { ok: false, error: { code: "already_claimed" } } }),
    claimStage({ check: ok, accountProblem: "not in wallet" }),
    claimStage({ check: ok, bridgeProblem: "not read" }),
    claimStage({ check: ok }),
    claimStage({ check: ok, asking: true }),
    claimStage({ check: ok, needs: { needs: "connect" } }),
    claimStage({ check: ok, uncertain: { needs: "uncertain" } }),
    claimStage({ check: ok, job: { state: "running" } }),
    claimStage({ check: ok, job: { state: "done" } }),
    claimStage({ check: ok, job: { state: "failed" } }),
  ], ["missing", "start", "checking", "refused", "elsewhere", "wrong_bridge", "ready", "asking", "needs", "uncertain", "running", "done", "failed"]);
  // The account must be in this LEZ 0.4 wallet; the sentence says how a LEZ 0.3 one gets there.
  check("account in wallet", claimAccountProblem("Public/A", [{ account: "Public/A" }]), "");
  const away = claimAccountProblem("Public/B", [{ account: "Public/A" }]);
  check("account elsewhere", away.startsWith("This claim file pays Public/B, which isn't in your LEZ 0.4 wallet") && away.includes("Add that account to this wallet"), true);
  // Which bridge, and whether this wallet reads it.
  check("bridge v3 read", claimBridge(V3, [V2, V3], labels), { label: "bridge v3", problem: "" });
  check("bridge not read", claimBridge(V2, [V3], labels).problem.startsWith("This claim file is for bridge v2"), true);
  check("other deployment, newest first", [otherDeployment("bridge-test-network-v3"), otherDeployment("bridge-test-network"), otherDeployment("bridge-test-network-v5"), otherDeployment("bridge-test-network-v4")],
    ["bridge-test-network-v5", "bridge-test-network-v5", "bridge-test-network-v4", "bridge-test-network-v5"]);
  check("other deployment: the ones tried are skipped", [otherDeployment("bridge-test-network-v3", ["bridge-test-network-v5", "bridge-test-network-v4"]), otherDeployment("bridge-test-network", ["bridge-test-network-v5", "bridge-test-network-v4", "bridge-test-network-v3"])],
    ["bridge-test-network", ""]);
  // A claim already running or done for this file is found, never started twice.
  const jobs = [{ id: "j2", state: "done", account: "Public/A", leaf_index: 7 }, { id: "j1", state: "running", check: "rc-0" }];
  check("job for this file", claimJobFor(jobs, ok).id, "j2");
  check("job by check id", claimJobFor([{ id: "j3", check: "rc-1", state: "running" }], ok).id, "j3");
  check("no job for another leaf", claimJobFor([{ id: "j4", state: "running", account: "Public/A", leaf_index: 8 }], ok), null);
  check("running job on reopen", runningClaimJob(jobs).id, "j1");
  // Progress.
  check("phases relay", claimPhases({ state: "running", phase: "relay" }).map((p) => (p.done ? "d" : p.now ? "n" : "-")).join(""), "dn-");
  check("phases done", claimPhases({ state: "done", phase: "done" }).every((p) => p.done), true);
  // Busy (nothing sent: Claim again) vs no answer (a request may be waiting: look first).
  check("busy again", claimFailure("Your Names Wallet is busy; nothing was sent; try again.").again, true);
  const silent = claimFailure("Your Names Wallet didn't answer in time (x). Nothing was sent; try again.");
  check("no answer: look first, as a wait", [silent.again, silent.line.includes("If one shows on this page, answer it"), silent.kind], [false, true, "waiting"]);
  // The buttons the lines name are the ones on the screen (Continue), never a "Claim" that isn't there.
  check("busy names Continue, a wait", [claimFailure("Your Names Wallet is busy; nothing was sent; try again.").line.includes("Press Continue"), claimFailure("Your Names Wallet is busy").kind], [true, "waiting"]);
  check("no claim line names a missing Claim button", [claimFailure("Your Names Wallet is busy").line, silent.line].some((l) => /press Claim/i.test(l)), false);
  check("module busy", claimFailure("still answering an earlier call").again, true);
  check("error titles", [claimErrorTitle("already_claimed"), claimErrorTitle("other_vault"), claimErrorTitle("zzz")], ["Already claimed", "This deposit went to another vault", "The claim can't go on"]);
  check("claim input", ["", "{\"format\":\"logos-bridge-claim\"}", "{}", "/tmp/c.json", "file:///c.json", "hello"].map((t) => claimInput(t).kind + (claimInput(t).problem ? "!" : "")),
    ["empty", "json", "json!", "path", "path", "other!"]);
  // The access sheet ticks only the claim's account when the bridge asks, if the wallet has it.
  const access = { kind: "connect", app: "lez_bridge", choices: [{ account: "Public/M" }, { account: "Public/A" }] };
  check("claim account ticked", preTicked(access, false, "Public/A"), ["Public/A"]);
  check("hint not in wallet", preTicked(access, false, "Public/Z"), []);
  check("module hint", preTicked(Object.assign({ account_hint: "Public/M" }, access), false, ""), ["Public/M"]);
}
check("publisher checking", publisherLine({ status: "checking" }), { text: "Checking who publishes it…", tone: "plain" });
{
  // M-2: the ticks are set again whenever what the sheet knows changes, not only per request.
  const checking = { id: "r1", publisher: { status: "checking" }, checking: true };
  const fake = { id: "r1", publisher: { status: "mismatch" }, checking: false };
  const warned = { id: "r1", publisher: { status: "verified" }, checking: false, sheet: { warnings: ["unverified"] } };
  check("tick key changes on status", [requestTickKey(checking) !== requestTickKey(fake), requestTickKey(fake) !== requestTickKey(warned), requestTickKey(fake) === requestTickKey({ ...fake })], [true, true, true]);
  check("tick key of nothing", requestTickKey(null), "");
  check("tick key changes when a warning is replaced by another (same count)",
    requestTickKey({ id: "r1", sheet: { warnings: ["A"] } }) !== requestTickKey({ id: "r1", sheet: { warnings: ["B"] } }), true);
  check("warnings as a set: texts and a failed publisher by status",
    [requestWarnings(warned, false), requestWarnings(fake, true), requestWarnings({ id: "r1", warnings: ["b", "a", "a"] }, false), requestWarnings(null, true)],
    [["unverified"], ["publisher failed: mismatch"], ["a", "b"], []]);
}
{
  // F1 (review hy4-1121): the person's ticks stay only while nothing the sheet warns about is
  // new; a failed publisher check that comes back unticks again, as does warning A → B.
  const at = (publisher, extra) => Object.assign({ id: "r1", publisher: { status: publisher }, checking: publisher === "checking" }, extra || {});
  const failed = (r) => ["mismatch", "not_published", "no_such_name"].indexOf(r.publisher.status) >= 0;
  const run = (states, touchedAt) => {
    let last = null, out = [];
    states.forEach((r, i) => {
      const step = tickStep(last, r, failed(r), touchedAt.indexOf(i) >= 0);
      out.push(step.action);
      last = { key: step.key, id: step.id, warnings: step.warnings };
    });
    return out;
  };
  // 1 checking → 2 publisher fails → (3 the person ticks, and ticks "I've read") → 4 unavailable → 5 fails again.
  check("F1: checking, fails, ticked, unavailable, fails again",
    run([at("checking"), at("mismatch"), at("unavailable"), at("mismatch")], [2, 3]),
    ["reset", "reset", "keep", "reset"]);
  check("F1: checking ↔ unavailable flips keep the person's ticks", run([at("checking"), at("unavailable"), at("checking"), at("unavailable")], [1, 2, 3]),
    ["reset", "keep", "keep", "keep"]);
  check("F1: untouched ticks are set again on any change", run([at("checking"), at("unavailable")], []), ["reset", "reset"]);
  check("F1: warning A replaced by B at the same count unticks", run([at("unavailable", { sheet: { warnings: ["A"] } }), at("unavailable", { sheet: { warnings: ["B"] } })], [1]),
    ["reset", "reset"]);
  check("F1: a warning going away keeps, coming back unticks",
    run([at("unavailable", { sheet: { warnings: ["A"] } }), at("unavailable"), at("unavailable", { sheet: { warnings: ["A"] } })], [1, 2]), ["reset", "keep", "reset"]);
  check("F1: nothing changed", tickStep({ key: requestTickKey(at("unavailable")), id: "r1", warnings: [] }, at("unavailable"), false, true).action, "same");
  check("F1: another request always resets", tickStep({ key: requestTickKey(at("unavailable")), id: "r1", warnings: [] }, at("unavailable", { id: "r2" }), false, true).action, "reset");
}
{
  // One access sheet for a plain request_access: nothing ticked, the full sheet, from start to end.
  const choices = [{ account: "Public/46nzn" }, { account: "Private/8DdTr" }, { account: "Public/AxPX" }];
  const plain = { kind: "connect", app: "vesting_ui", choices };
  check("plain access: nothing ticked, checking or not, publisher unavailable or not",
    [preTicked({ ...plain, checking: true }, false, ""), preTicked(plain, false, ""), preTicked({ ...plain, publisher: { status: "unavailable" } }, false, ""), preTicked(plain, false, undefined)],
    [[], [], [], []]);
  // 0.21.1 (round 7): what this app was already given, or had until it dropped its own access to
  // ask again (Vest's "Share a private account": the module marks it `shared_before`), is ticked
  // again, private too, so adding one account doesn't lose the others. A new private one never is.
  check("plain access: what the app has or had is ticked again (the person shared it already)",
    [preTicked({ ...plain, choices: choices.map((c) => ({ ...c, granted: c.account === "Private/8DdTr" })) }, false, ""),
     preTicked({ ...plain, choices: choices.map((c) => ({ ...c, shared_before: c.account === "Public/AxPX" })) }, false, ""),
     preTicked({ ...plain, account_hint: "Public/46nzn", choices: choices.map((c) => ({ ...c, shared_before: c.account === "Public/AxPX" })) }, false, ""),
     preTicked({ ...plain, account_hint: "Private/8DdTr", choices: choices.map((c) => ({ ...c, shared_before: c.account === "Public/AxPX" })) }, false, "")],
    [["Private/8DdTr"], ["Public/AxPX"], ["Public/AxPX", "Public/46nzn"], ["Public/AxPX"]]);
  check("re-asking keeps the full sheet (private accounts in view): no hint, or a hint with accounts ticked again",
    [connectShort(plain, "", ["Public/AxPX"]),
     connectShort({ ...plain, account_hint: "Public/46nzn", choices: choices.map((c) => ({ ...c, shared_before: c.account === "Private/8DdTr" })) }, "", ["Private/8DdTr", "Public/46nzn"])],
    [false, false]);
  check("plain access: an account field on it ticks nothing", preTicked({ ...plain, account: "Private/8DdTr" }, false, ""), []);
  check("app's hint: public ticked, private never",
    [preTicked({ ...plain, account_hint: "Public/AxPX" }, false, ""), preTicked({ ...plain, account_hint: "Private/8DdTr" }, false, "")], [["Public/AxPX"], []]);
  check("this app's own screen's hint (the bridge's private claim) still ticks", preTicked({ ...plain, app: "lez_bridge" }, false, "Private/8DdTr"), ["Private/8DdTr"]);
  check("short access sheet only when an account was named and ticked",
    [connectShort(plain, "", []), connectShort(plain, "", ["Public/AxPX"]), connectShort({ ...plain, account_hint: "Public/AxPX" }, "", ["Public/AxPX"]),
     connectShort({ ...plain, account_hint: "Private/8DdTr" }, "", []), connectShort({ ...plain, app: "lez_bridge" }, "Public/AxPX", ["Public/AxPX"]), connectShort({ kind: "programs" }, "x", ["x"])],
    [false, false, true, false, true, false]);
}
{
  // The app's module name, cleaned and cut to 40 characters.
  check("appLabel", [appLabel("vesting_ui"), appLabel("Wal\u202Elet\n"), appLabel("x".repeat(60)).length, appLabel("  "), appLabel(""), appLabel(null)],
    ["vesting_ui", "Wallet", 40, "", "", ""]);
  // F2: back to the app only after a fresh read shows nothing else waiting.
  check("othersWaiting", [othersWaiting([], "a"), othersWaiting([{ id: "a" }], "a"), othersWaiting([{ id: "a" }, { id: "b" }], "a"), othersWaiting(null, "a")], [0, 0, 1, -1]);
}
check("publisher copy", publisherLine({ status: "mismatch", publisher: "forumer" }).tone, "warn");
check("publisher unknown name", publisherLine({ status: "no_such_name", publisher: "x" }).text, "Claims x, which isn't a registered name.");
check("publisher unclaimed", publisherLine({ status: "unclaimed" }).tone, "plain");
check("publisher none", [publisherLine(null), publisherLine({ status: "other" }), publisherLine("x")], [null, null, null]);
const source = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8").split("\n");
const dotted = source
  .map((line, i) => [i + 1, line.replace(/"(\\.|[^"\\])*"|'(\\.|[^'\\])*'|\/\/.*$/g, '""')])
  .filter(([, line]) => reserved.test(line))
  .map(([n]) => n);
check("no reserved word after a dot in Main.qml", dotted, []);
// The Wallet screen's rows.
check("addDigits", [addDigits("999", "1"), addDigits("34002373886", "1191220464"), addDigits("99999999999999999999", "1"), addDigits("x", "1")], ["1000", "35193594350", "100000000000000000000", null]);
{
  const rows = walletAssets({ balance: "250000000", public: { account: "C", balance: "1250000" } },
    [{ account: "Private/a", account_kind: "private", definition: "D1", name: "Gold", balance: "40" }], ["D1", "D2"], { D2: "Silver" },
    [{ key: KEY, balance: "5" }, { key: KEY, balance: "7" }], false);
  check("walletAssets ids", rows.map(r => r.id), ["lez-private", "lez-public", "token-D1-private", "token-D2", "chain"]);
  check("walletAssets watched token", [rows[3].title, rows[3].balance, rows[3].where], ["Silver", "0", "None yet"]);
  check("walletAssets chain total", [rows[4].balance, rows[4].stakable], ["12", true]);
  const down = walletAssets(null, null, [], {}, null, true);
  check("walletAssets node down", down.map(r => [r.id, r.balance, r.where]), [["chain", null, "Node not running"]]);
  check("walletAssets nothing yet", walletAssets(undefined, null, [], {}, null, false), []);
}
// The Wallet's groups and the Staking table.
check("subDigits", [subDigits("1000", "1"), subDigits("210939029", "210939029"), subDigits("5", "6"), subDigits("100000000000000000000", "1")], ["999", "0", null, "99999999999999999999"]);
{
  const accounts = [
    { account: "Public/CCVd", kind: "public", label: null, balance: "38858810170", default: true },
    { account: "Private/yGrP", kind: "private", label: null, balance: "40599000", default: true },
    { account: "Private/HqRv", kind: "private", label: null, balance: "1000", default: false },
  ];
  const stake = { staked: "210939029", claimable: "0", vouchers: 0 };
  const g = walletGroups(null, accounts, null, [], {}, [{ key: KEY, balance: "210939029" }], false, stake);
  check("walletGroups ids", g.map(x => x.id), ["lez", "chain"]);
  check("walletGroups lez rows", g[0].rows.map(r => [r.title, r.canSend]), [["Private account", true], ["Private account", false], ["Public account", true]]);
  check("walletGroups lez total", g[0].total, "38899410170");
  check("walletGroups all staked", g[1].note, "1 key on your node · all staked");
  const more = walletGroups(null, accounts, null, [], {}, [{ key: KEY, balance: "215939029" }], false, stake);
  check("walletGroups not counted yet", more[1].note, "1 key on your node · 5,000,000 not counted yet");
  check("walletGroups fallback", walletGroups({ balance: "5", account: "a", public: { account: "b", balance: "7" } }, null, null, [], {}, null, false, null).map(x => [x.id, x.total]), [["lez", "12"]]);
  // cli_balance with no default private account: account and balance null, the public one still shown.
  check("walletGroups fallback no private", walletGroups({ balance: null, account: null, public: { account: "b", balance: "7" }, waiting: null }, null, null, [], {}, null, false, null).map(x => [x.id, x.total, x.rows.map(r => r.id)]), [["lez", "7", ["lez-public"]]]);
  // LP-0022 accounts: labels title the rows; one the node takes at its next start can't send yet.
  const NEW = "ab".repeat(32);
  const labelled = walletGroups(null, null, null, [], {}, [{ key: KEY, balance: "5", label: "Main", ready: true }, { key: NEW, balance: null, title: "names-1", label: "", ready: false }], false, null);
  check("walletGroups chain labels", labelled[0].rows.map(r => [r.title, r.sub, r.canSend, r.balance]),
    [["Main", "Public · " + keyShown(KEY), true, "5"], ["Account", "Public · abababab…abab · your node uses it from its next start", false, null]]);
  check("walletGroups chain later", [labelled[0].note, labelled[0].total], ["2 keys on your node · 1 from its next start", "5"]);
  check("chainKeyTitle", [chainKeyTitle({ key: KEY }), chainKeyTitle({ key: KEY, label: "  " }), chainKeyTitle({ key: KEY, label: "Savings", title: "names-2" })], ["Node key", "Node key", "Savings"]);
  check("chainUsable", [chainUsable(null), chainUsable([{ key: KEY, balance: "5" }, { key: NEW, balance: null, ready: false }, { key: "cd", balance: "0", ready: true }]).map(a => a.key)], [null, [KEY, "cd"]]);
  check("chainKeySub ready", chainKeySub({ key: KEY, ready: true }), "Public · " + keyShown(KEY));
  // The account page offers no address, Receive or Bridge for an account the node takes at its
  // next start (verify render wallet-chain-notready-page showed Address + Copy and Receive).
  check("walletGroups chain later rows", labelled[0].rows.map(r => r.later), [false, true]);
  check("chainLaterNote", [chainLaterNote().includes("next start"), chainLaterNote().includes("don't have anything sent to it")], [true, true]);
  check("walletGroups node down", walletGroups(null, null, null, [], {}, null, true, null).map(x => [x.id, x.total, x.note]), [["chain", null, "Node not running"]]);
  // A name is matched to the account its profile's npk points at.
  const npkAccounts = accounts.concat([{ account: "Private/Jef1", kind: "private", label: null, balance: "7", default: false, npk: "AB".repeat(32) }]);
  const withNames = walletGroups(null, npkAccounts, null, [], {}, null, false, null, { ["ab".repeat(32)]: ["jefdiesel"] });
  const jefRow = withNames[0].rows.find(r => r.account === "Private/Jef1");
  check("walletGroups name row", [jefRow.title, jefRow.name, jefRow.sub], ["jefdiesel", "jefdiesel", "Private · receives payments to jefdiesel"]);
  check("walletGroups names count", withNames[0].note, "4 accounts · 1 name");
  // The paying account is shown as you, by your main name's display name.
  const asYou = walletGroups(null, accounts, null, [], {}, null, false, null, {}, "jefdiesel", "Jef");
  // The paying account isn't the main name's: no name, no picture (only the account a name is paid into carries it).
  check("walletGroups paying account unnamed", [asYou[0].rows[0].title, asYou[0].rows[0].name], ["Private account", ""]);
  check("stakeTable", stakeTable(stake, [{ key: KEY, balance: "215939029" }]), { held: "215939029", staked: "210939029", waiting: "5000000", claimable: "0", vouchers: 0 });
}

{
  const now = 1792000000000;
  const KEY = "7a6223abde07c0c278d203973fd233ab3e47b2bfa53c8ed3d74d5f453a552a2a";
  const bridge = { kind: "bridge", chain: "logos", from: KEY, to: "Public/9W9huNeAds11pdGpMijrdhTkSQ8upNudRnrZJbNNWfoW", amount: "1000000", state: "in_block", at: now - 2 * 3600 * 1000 };
  check("activityLine bridge", activityLine(bridge, now), { title: "Bridge to LEZ 0.3", sub: "from key 7a6223ab…2a2a into Public 9W9huNeA…WfoW", amount: "1,000,000", sign: "-", state: "On its way — LEZ credits it once the Logos block is final (about 12 h)", tone: "warn", ago: "2 h ago" });
  check("activityLine arrived", activityLine({ kind: "arrived", chain: "lez", to: "Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk", amount: "5", state: "arrived", at: now }, now).sign, "+");
  check("activityLine split", activityLine({ kind: "split", chain: "logos", from: KEY, amount: "1000000", fee: "2018", state: "in_block", at: now }, now).title, "Made a note of exactly 1,000,000");
  check("activityLine failed pay", activityLine({ kind: "pay", chain: "lez", name: "ada", amount: "7", state: "failed", at: now }, now).tone, "bad");
  check("activityLine receive_privately", [activityLine({ kind: "receive_privately", chain: "lez", name: "xferecho", fee: { about: "400000", at_most: "900000", paid: "417376" }, state: "done", at: now }, now).title, activityLine({ kind: "receive_privately", chain: "lez", name: "xferecho", fee: { about: "400000", at_most: "900000", paid: "417376" }, state: "done", at: now }, now).sub], ["Private payments to xferecho", "on LEZ 0.3, new receiving keys · fee 417,376"]);
  check("activityLine bridge not followed", activityLine(Object.assign({}, bridge, { to_before: null, followed: false }), now).state, "In a block · its arrival on LEZ 0.3 can't be followed here");
  check("activityLine nothing claimed", activityLine({ kind: "receive", chain: "lez", claimed: false, state: "done", at: now }, now).title, "Nothing claimed");
  // A send whose module restarted mid-way, or whose job record was pruned: not "failed", not "done".
  const unsure = activityLine({ kind: "pay_account", chain: "lez", to: "Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk", amount: "100", state: "unknown", at: now }, now);
  check("activityLine unknown", [unsure.state, unsure.tone], ["Outcome unknown · check the balance", "warn"]);
  // An arrival whose window had a fee the module couldn't know claims no figure, only a least one.
  const least = activityLine({ kind: "arrived", chain: "lez", to: "Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk", amount: null, at_least: "95648", state: "arrived", at: now }, now);
  check("activityLine arrived at least", [least.amount, least.sign, least.sub], ["", "", "in Public CCVd76Tk…pKnk on LEZ 0.3 · at least 95,648"]);
  check("activityFor", activityFor([bridge, { kind: "pay", name: "ada" }], KEY).length, 1);
  // Zones (LP-0022): the same keys are the same LEZ account ID on every zone, so an account's
  // page lists the zone in use only; a Logos Blockchain key's page and a name's are not narrowed.
  {
    const ACC = "Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk";
    const B = "0303030303030303030303030303030303030303030303030303030303030303";
    const rows = [
      { id: "h", kind: "pay_account", chain: "lez", from: ACC, amount: "1" },
      { id: "b", kind: "pay_account", chain: "lez", zone: B, from: ACC, amount: "2" },
      { id: "bh", kind: "bridge", chain: "logos", from: KEY, to: ACC, amount: "3" },
      { id: "bb", kind: "bridge", chain: "logos", zone: B, from: KEY, to: ACC, amount: "4" },
    ];
    const ids = (who, zone) => activityFor(rows, who, zone).map((e) => e.id);
    check("activityFor on home", ids(ACC, "home"), ["h", "bh"]);
    check("activityFor on a zone", ids(ACC, B), ["b", "bb"]);
    check("activityFor with no zone given", ids(ACC), ["h", "b", "bh", "bb"]);
    check("activityFor a chain key is every zone's", ids(KEY, B), ["bh", "bb"]);
    const line = (fields) => activityLine(Object.assign({ kind: "pay", chain: "lez", name: "ada", amount: "7", state: "done", at: now }, fields), now).sub;
    check("activityLine names the zone", [line({ zone: B, zone_name: "Games zone" }).endsWith(" · zone Games zone"), line({ zone_name: "Home" }).endsWith(" · zone Home"),
      line({ zone: B, zone_name: null }).endsWith(" · a zone removed since"), / zone /.test(line({}))], [true, true, true, false]);
  }
  check("agoShown", [agoShown(now - 5000, now), agoShown(now - 3 * 86400000, now)], ["just now", "3 d ago"]);
  check("agoShown in seconds", agoShown(Math.floor(now / 1000) - 7200, now), "2 h ago");
  // activity-public-send-says-proving: a public send in flight said "Proving…".
  const flying = (fields) => activityLine(Object.assign({ chain: "lez", state: "sending", to: "Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk", amount: "1000", at: Math.floor(now / 1000) }, fields), now).state;
  check("activityLine public sends are sending", [flying({ kind: "pay_account", private: false }), flying({ kind: "token_send", from: "Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk" }), flying({ kind: "pay_account", private: true }), flying({ kind: "shield" }), flying({ kind: "receive" }), flying({ kind: "pay", from: "Private/yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z" }), activityLine({ kind: "send", chain: "logos", state: "sending", at: now }, now).state], ["Sending…", "Sending…", "Proving…", "Proving…", "Proving…", "Proving…", "Sending…"]);
  // activity-bridge-row-wording: 2 h, 3 d and 1090 d old all said "arrives in about 12 h".
  check("activityLine bridge overdue", [activityLine(bridge, now).state, activityLine(Object.assign({}, bridge, { at: Math.floor(now / 1000) - 259200 }), now).state, activityLine(Object.assign({}, bridge, { at: 1700000000 }), now).state], ["On its way — LEZ credits it once the Logos block is final (about 12 h)", "In a block · should have arrived by now; check the balance", "In a block · should have arrived by now; check the balance"]);
  // single-bridge-false-arrival-on-foreign-credit-at-least-amount: bridges matched together
  // by one credit are hedged, one matched by its own credit is not.
  check("activityLine bridge arrived hedged", [activityLine(Object.assign({}, bridge, { state: "arrived" }), now).state, activityLine(Object.assign({}, bridge, { state: "arrived", maybe: true }), now).state], ["Arrived on LEZ 0.3", "A credit of the same total as your bridges reached LEZ"]);
  // late-or-expired-bridge-arrival-logged-twice / expired-bridge-takes-later-bridges-credit:
  // a bridge not credited within 2 days is overdue (still followed by its receipt), and one
  // credited after that arrives late, as one row.
  const overdue = activityLine(Object.assign({}, bridge, { state: "expired", followed: true }), now);
  check("activityLine bridge expired", [overdue.state, overdue.tone, activityLine(Object.assign({}, bridge, { state: "expired", followed: false }), now).state],
    ["Not credited on LEZ 0.3 after 2 days · still followed; check the balance", "warn", "Not seen on LEZ 0.3 after 2 days · check the balance"]);
  check("activityLine bridge arrived late", activityLine(Object.assign({}, bridge, { state: "arrived", late: true }), now).state, "Arrived on LEZ 0.3, late");
  // claim-entry-not-on-credited-accounts-page-and-shown-as-credit-on-payer: the module's
  // reply for a live 2-account claim (payer E3, two accounts credited 2,000,000 each).
  const claim = { all: true, amount: "4000000", at: 1794204085, chain: "lez", fee: { about: "5070616", at_most: "8239751", paid: "6972097" }, from: "Private/E3j7HPx3ZhoqRnB9BtMsGjWixbms3n9kamGKXKkjiuy5", id: "1794204085-receive", kind: "receive", received: { "Private/6MJ8W5vH7vTLPpCcnuA87YU3foxrx676CkzvtGHfBJXC": "2000000", "Private/9drrc1ARLeTXhHrgV8r54iNiWDD6Rj3yUMxQJTditnaK": "2000000" }, seq: 10, state: "done" };
  const onPage = (entry, who) => activityFor([entry], who).map((x) => { const l = activityLine(x, 1794205600000, who); return [l.title, l.sign + l.amount, l.sub]; });
  check("claim on a credited page", onPage(claim, "Private/9drrc1ARLeTXhHrgV8r54iNiWDD6Rj3yUMxQJTditnaK"), [["Claimed waiting payments", "+2,000,000", "on LEZ 0.3, into your private accounts"]]);
  check("claim on the other credited page", onPage(claim, "Private/6MJ8W5vH7vTLPpCcnuA87YU3foxrx676CkzvtGHfBJXC").length, 1);
  check("claim on the payer's page", onPage(claim, claim.from), [["Paid the fee to claim waiting payments", "-6,972,097", "on LEZ 0.3, into your other private accounts"]]);
  check("claim in the wallet's history", [activityLine(claim, 1794205600000).sign, activityLine(claim, 1794205600000).amount], ["+", "4,000,000"]);
  // The live 1-account claim (seq 9): its `to` is the credited account.
  const one = Object.assign({}, claim, { amount: "2000000", fee: { about: "5070616", at_most: "8239751", paid: "5070616" }, received: { "Private/6MJ8W5vH7vTLPpCcnuA87YU3foxrx676CkzvtGHfBJXC": "2000000" }, to: "Private/6MJ8W5vH7vTLPpCcnuA87YU3foxrx676CkzvtGHfBJXC" });
  check("one claim, payer and credited pages", [onPage(one, one.from)[0][1], onPage(one, one.to)[0][1]], ["-5,070,616", "+2,000,000"]);
  // A payer credited too: its own credit, with the fee it paid beside it.
  const both = Object.assign({}, claim, { received: { [claim.from]: "3000000" } });
  check("claim payer also credited", onPage(both, claim.from), [["Claimed waiting payments", "+3,000,000", "on LEZ 0.3, into your private accounts · fee 6,972,097"]]);
  // partial-claim-job-and-pages-say-nothing-true: 1 of 2 claims landed (R1), R2's credit waits,
  // the payer paid one claim's fee. Partly done on all three pages, each in its own words.
  const R1 = "Private/6MJ8W5vH7vTLPpCcnuA87YU3foxrx676CkzvtGHfBJXC", R2 = "Private/9drrc1ARLeTXhHrgV8r54iNiWDD6Rj3yUMxQJTditnaK";
  const partial = Object.assign({}, claim, { amount: "1000000", to: R1, received: { [R1]: "1000000" }, left: { [R2]: "1000000" }, fee: { about: "10141232", at_most: "16479502", paid: "5070616" }, state: "partial" });
  check("partial claim on the credited page", onPage(partial, R1), [["Claimed waiting payments", "+1,000,000", "on LEZ 0.3, into your private accounts · some still wait"]]);
  check("partial claim on the waiting page", onPage(partial, R2), [["Still waiting to be claimed", "1,000,000", "on LEZ 0.3, not claimed yet: claim it with Receive"]]);
  check("partial claim on the payer's page", onPage(partial, claim.from), [["Paid the fee to claim waiting payments", "-5,070,616", "on LEZ 0.3, into your other private accounts"]]);
  check("partial claim state", [activityLine(partial, 1794205600000).state, activityLine(partial, 1794205600000).tone], ["Partly done · see what's left", "warn"]);
  // incoming-payment-shown-as-outgoing-on-receiving-accounts-page: a payment into A showed
  // "Paid Public A ... -1,000" on A's own page.
  const A = "Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk", P = "Private/yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z";
  const paid = { kind: "pay_account", chain: "lez", from: P, to: A, amount: "1000", private: true, fee: { about: null, at_most: null, paid: "70000" }, state: "done", at: 1794200000 };
  check("payment on the payee's page", onPage(paid, A), [["Received from Private yGrPEbP3…fe4Z", "+1,000", "on LEZ 0.3"]]);
  check("payment on the payer's page", onPage(paid, P), [["Paid Public CCVd76Tk…pKnk", "-71,000", "on LEZ 0.3, from your private account · fee 70,000"]]);
  check("token on the payee's page", onPage({ kind: "token_send", chain: "lez", from: P, to: A, amount: "50", state: "done", at: 1794200000 }, A)[0].slice(0, 2), ["Received a token from Private yGrPEbP3…fe4Z", "+50"]);
  // A bridge in a block hasn't reached LEZ yet: no "+" until it arrives.
  check("bridge on the LEZ account's page", onPage(Object.assign({}, bridge, { to: A, fee: "100000" }), A)[0].slice(1), ["1,000,000", "from key 7a6223ab…2a2a into Public CCVd76Tk…pKnk"]);
  check("bridge arrived on the LEZ account's page", onPage(Object.assign({}, bridge, { to: A, state: "arrived" }), A)[0][1], "+1,000,000");
  // payee-page-failed-or-pending-payment-reads-received-plus: a payment that didn't land
  // read "Received from … +1,000 · Didn't go through" on the payee's page.
  const row = (fields) => { const l = activityLine(Object.assign({}, paid, fields), 1794205600000, A); return [l.title, l.sign + l.amount, l.state]; };
  check("payee page: sending, failed, unknown", [row({ state: "sending" }), row({ state: "failed" }), row({ state: "unknown" })], [
    ["Payment from Private yGrPEbP3…fe4Z", "1,000", "Proving…"],
    ["Payment from Private yGrPEbP3…fe4Z", "1,000", "Didn't go through"],
    ["Payment from Private yGrPEbP3…fe4Z", "1,000", "Outcome unknown · check the balance"]]);
  check("payee page: a token that failed", onPage({ kind: "token_send", chain: "lez", from: P, to: A, amount: "50", state: "failed", at: 1794200000 }, A)[0].slice(0, 2), ["Token payment from Private yGrPEbP3…fe4Z", "50"]);
  check("payee page: a failed bridge", onPage(Object.assign({}, bridge, { to: A, state: "failed" }), A)[0][1], "1,000,000");
  const failedClaim = Object.assign({}, claim, { state: "failed" });
  check("credited page: a failed claim", onPage(failedClaim, "Private/9drrc1ARLeTXhHrgV8r54iNiWDD6Rj3yUMxQJTditnaK"), [["Claim of waiting payments", "2,000,000", "on LEZ 0.3, into your private accounts"]]);
  check("wallet history: a failed claim and a failed send", [activityLine(failedClaim, 1794205600000).sign, activityLine(Object.assign({}, paid, { state: "failed" }), 1794205600000).sign], ["", ""]);
  check("payer page: a payment in flight still leaves", onPage(Object.assign({}, paid, { state: "sending" }), P)[0][1], "-1,000");
  check("Logos Blockchain send into a key: in a block is received", onPage({ kind: "send", chain: "logos", from: KEY, to: "39".repeat(32), amount: "700", state: "in_block", at: 1794200000 }, "39".repeat(32))[0].slice(0, 2), ["Received on the Logos Blockchain", "+700"]);
  // account-page-address-line-useless: the prefix ate the shown characters.
  check("keyShown account", [keyShown(A), keyShown(P), keyShown("Public/11111111111111111111111111111111")], ["Public/CCVd76Tk…pKnk", "Private/yGrPEbP3…fe4Z", "Public/11111111…1111"]);
  check("bridge on the key's page", onPage(Object.assign({}, bridge, { to: A }), bridge.from)[0][1], "-1,000,000");
}

// LP-0022 gas: the node's own estimate in a chain plan's confirm step (chain_fee.rs).
// Imported here, not on the import line above, which other branches also extend (imports are hoisted).
import { chainFeeLine, claimFeeLine } from "./qml/logic.mjs";
check("chainFeeLine estimate", chainFeeLine({ amount: "3000", fee_about: "834" }), "About 834, paid from the key's notes: your node's figure at its gas prices now. The fee paid is shown once it's sent.");
check("chainFeeLine no estimate", chainFeeLine({ amount: "3000", fee_about: null }), "Your node couldn't say in advance. The fee paid is shown once it's sent.");
check("chainFeeLine no plan", chainFeeLine(null), "");
check("chainFeeLine short", chainFeeLine({ amount: "1000", fee_about: null, cannot_pay_fee: true }), "That key's notes can't pay this amount and its fee: send a little less.");
// adv.py H4: the key's only note is a send's input still on its way; not "send less".
check("chainFeeLine in flight", chainFeeLine({ amount: "1000", fee_about: null, in_flight: true }), "Another transfer from this key is still waiting to land, and its notes can't be spent twice. Wait a minute for it to land, then try again.");
check("claimFeeLine warns", claimFeeLine({ reward_per_voucher: "38", fee_about: "1599", warning: "It costs more than it brings." }), "Each claim costs about 1,599 in fees and cashes one reward of 38. It costs more than it brings.");
check("claimFeeLine none", [claimFeeLine({ fee_about: null }), claimFeeLine(null)], ["", ""]);

// LP-0022 inscription: an app's request, approved in the Names app with a chain account.
import { inscribeTitle, inscribeChoice, inscribeFirstChoice, inscribeFee, inscribeCanApprove } from "./qml/logic.mjs";
{
  const K1 = "e3635f207984ae779cf76b5f20714b514373f61ff96260879fe0a6d71f2dce07", K2 = "39e16b432574571a6bcd8ee36e370589641bd9f35367f6f97a972453c46c3225";
  const request = { id: "r1", app: "testimonial_ui", text: "good wallet", choices: [{ key: K2, balance: "0" }, { key: K1, balance: "100000", label: "Savings" }] };
  check("inscribeTitle", [inscribeTitle(request), inscribeTitle(null)], ["testimonial_ui asks you to inscribe a testimonial on the Logos Blockchain", ""]);
  check("inscribeChoice", request.choices.map(inscribeChoice).concat([inscribeChoice({ key: K2, balance: "5", title: "names-1", label: "" })]), [
    { title: "Node key", sub: "39e16b43…3225 · holds 0" }, { title: "Savings", sub: "e3635f20…ce07 · holds 100,000" }, { title: "Account", sub: "39e16b43…3225 · holds 5" }]);
  // An empty account can't pay the fee: it isn't the one ticked.
  check("inscribeFirstChoice", [inscribeFirstChoice(request.choices), inscribeFirstChoice([{ key: K2, balance: "0" }]), inscribeFirstChoice([]), inscribeFirstChoice(undefined)], [K1, "", "", ""]);
  check("inscribeFee", [inscribeFee("", null, ""), inscribeFee(K1, null, ""), inscribeFee(K1, { fee_estimate: "1086" }, ""), inscribeFee(K1, { fee_estimate: null }, ""),
    inscribeFee(K1, null, "That key doesn't hold enough for this and its fee.")], [
    { text: "Choose the account that pays it", tone: "plain" }, { text: "Asking your node…", tone: "plain" },
    { text: "About 1,086, paid from this account: your node's figure at its gas prices now. The fee paid is shown once it's sent.", tone: "plain" },
    { text: "Your node couldn't say in advance. The fee paid is shown once it's sent.", tone: "plain" },
    { text: "That key doesn't hold enough for this and its fee.", tone: "bad" }]);
  const can = (over) => inscribeCanApprove(Object.assign({ request, chosen: K1, plan: { fee_estimate: "1086" }, problem: "", busy: false, risky: false, understood: false }, over));
  check("inscribeCanApprove", [can({}), can({ chosen: "" }), can({ plan: null }), can({ problem: "short" }), can({ busy: true }), can({ risky: true }), can({ risky: true, understood: true }),
    can({ plan: { fee_estimate: null } }), can({ request: Object.assign({}, request, { node: "Your Logos Blockchain node isn't running." }) }), can({ request: null })],
    [true, false, false, false, false, false, true, true, false, false]);
  check("history: an inscription", [activityLine({ kind: "inscribe", chain: "logos", from: K1, hash: "ab".repeat(32), fee: "1086", state: "in_block", at: 1794200000 }, 1794205600000)].map(l => [l.title, l.sub, l.amount, l.sign, l.state]),
    [["Inscribed a testimonial", "on the Logos Blockchain, from key e3635f20…ce07 · fee 1,086", "1,086", "-", "In a block"]]);
}

// The bridge test network (LEZ 0.4): accounts asked about, amounts with decimals, status lines.
{
  const OWNER = "CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk";
  const OTHER = "BVDcg8SbSdCTKzx4mJbSpVgEuaoPEMhxmmRwvVCGyBnD";
  check("net names", [NET_03.version + " " + NET_03.name, NET_04.version + " " + NET_04.name], ["LEZ 0.3 old testnet", "LEZ 0.4.1 LEZ testnet"]);
  check("publicAccounts from both reads, once, no private",
    publicAccounts({ public: { account: OWNER, balance: "0" }, accounts: [{ account: "Public/" + OTHER, kind: "public" }, { account: "Private/" + OTHER, kind: "private" }] },
                   [{ account: "Public/" + OWNER, kind: "public" }]),
    ["Public/" + OWNER, "Public/" + OTHER]);
  check("publicAccounts nothing read", [publicAccounts(null, null), publicAccounts(undefined, [])], [[], []]);
  check("publicAccounts refuses junk", publicAccounts({ public: { account: "not an id" } }, [{ account: "Public/0OIl", kind: "public" }]), []);
  check("decimalShown", [decimalShown("100000000000000000", 18), decimalShown("123456789", 6), decimalShown("0", 6), decimalShown("1234567000000", 6), decimalShown("23786858", 0), decimalShown("1", 18), decimalShown("000100", 2)],
    ["0.1", "123.456789", "0", "1,234,567", "23,786,858", "0.000000000000000001", "1"]);
  check("decimalShown past 2^53", decimalShown("340282366920938463463374607431768211455", 18), "340,282,366,920,938,463,463.374607431768211455");
  const clock = (s) => "t" + s;
  const read = { channel: "b4a9", height: 1572, read_at: 100, bridge: true, token_problem: null, reset_at: null,
    tokens: [{ definition: "9ANd", symbol: "dUSDC", decimals: 6, name: "Wrapped dUSDC (demo)" }, { definition: "DbPG", symbol: "wETH", decimals: 18, name: "Wrapped Sepolia ETH (demo)" }],
    accounts: [{ account: "Public/" + OWNER, read_at: 100, height: 1572, found: true, native: "23786858", other_tokens: 0,
                 tokens: [{ definition: "9ANd", symbol: "dUSDC", decimals: 6, name: "Wrapped dUSDC (demo)", amount: "0" }, { definition: "DbPG", symbol: "wETH", decimals: 18, name: "Wrapped Sepolia ETH (demo)", amount: "100000000000000000" }] },
               { account: "Public/" + OTHER, read_at: 100, height: 1572, found: false, native: "0", other_tokens: 0, tokens: [] }] };
  check("bridgeNetStatus reading", bridgeNetStatus(null, clock), { line: "Reading the LEZ testnet…", tone: "plain", reset: "" });
  check("bridgeNetStatus never read, down", bridgeNetStatus({ read: null, error: "can't reach the bridge test network: it answered HTTP 502 instead of a reading" }, clock),
    { line: "Can't read the LEZ testnet: it answered HTTP 502 instead of a reading", tone: "bad", reset: "" });
  check("bridgeNetStatus fresh", bridgeNetStatus({ read, error: null }, clock), { line: "Updated t100 · block 1,572", tone: "plain", reset: "" });
  check("bridgeNetStatus stale", bridgeNetStatus({ read, error: "can't reach" }, clock).line, "Can't reach the LEZ testnet now. Showing what it said at t100.");
  check("bridgeNetStatus reset", bridgeNetStatus({ read: Object.assign({}, read, { reset_at: 90 }) }, clock).reset, "The LEZ testnet was reset at t90. What was held there before is gone; everything shown was read again. Settings → Network says whether it has new ids.");
  check("bridgeNetStatus reset, a custom network's name", bridgeNetStatus({ read: Object.assign({}, read, { reset_at: 90 }) }, clock, "Reset test chain").reset, "Reset test chain was reset at t90. What was held there before is gone; everything shown was read again. Settings → Network says whether it has new ids.");
  check("bridgeNetRows", bridgeNetRows(read).map((r) => [r.title, r.found, r.assets.map((a) => a.symbol + " " + a.amount)]),
    [["Public account CCVd76Tk…pKnk", true, ["LEZ 23,786,858", "dUSDC 0", "wETH 0.1"]], ["Public account BVDcg8Sb…yBnD", false, []]]);
  // A busy module is never an absent one.
  check("replyKind", [undefined, null, "", "Timed out", "{\"error\":\"call timed out\"}", "false",
      JSON.stringify({ success: true, value: 3 }), JSON.stringify(JSON.stringify({ success: false, error: "no" })), "No such method: mine", "module not found: names"].map((r) => replyKind(r).kind),
    ["busy", "busy", "busy", "busy", "busy", "busy", "ok", "error", "missing", "missing"]);
  // A wallet seen is never lost to a passing read: only a plain "no wallet" (wallet: false) changes it.
  {
    const seen = { wallet: true, public: "A", private: "P", cli: "/x" };
    check("mergeCliStatus keeps the public account a passing read missed", mergeCliStatus(seen, { wallet: true, public: null, private: null, cli: "/x" }).public, "A");
    check("mergeCliStatus: no answer keeps the last", mergeCliStatus(seen, undefined), seen);
    check("mergeCliStatus: the module saying no wallet is taken", mergeCliStatus(seen, { wallet: false, public: null }).wallet, false);
  }
  check("replyKind module busy", replyKind(JSON.stringify({ success: false, busy: true, value: null, error: "The wallet is busy; still working." })).kind, "busy");
  // The host bridge's own answers (LogosQmlBridge): no client or not reachable is missing; a timeout is busy.
  check("replyKind host answers", [JSON.stringify({ error: "Module not connected" }), JSON.stringify({ error: "Module not reachable", detail: "x" }),
      "Module not reachable yet", "Module not connected", JSON.stringify({ error: "timeout" })].map((r) => replyKind(r).kind),
    ["missing", "missing", "missing", "missing", "busy"]);
  // The reveal driver: a poll that fails (busy) mid-registration doesn't stop the reveal.
  {
    const due = [{ name: "m2-test", owner: "A", ready_at: 1000, stage: "committed" }];
    let askedAt = 0, sent = [], answers = ["busy", "busy-never", "ok"];
    const tick = (now) => {
      const item = revealNext(due, now, askedAt, 40000);
      if (item === null) return;
      askedAt = now;
      const answer = answers.shift();
      if (answer === "busy") askedAt = 0;          // a failed ask settles at once
      else if (answer === "ok") { sent.push(now); askedAt = 0 }
      // "busy-never": the host never answers; the ask is out until its patience runs out.
    };
    for (let now = 0; now <= 200000; now += 10000) tick(now);
    check("revealNext: before ready_at nothing; a failed ask and an unanswered one don't stop it", sent, [60000]);
  }
  check("revealLine", revealLine({ name: "a", display: "a", stage: "committed", ready_at: 900000, reveal_by: 86000000 }, 0, (ms) => String(Math.round(ms / 60000)) + "m"),
    "a: the reveal goes out at 15m (in 15 min). If Names is closed, you can finish until 1433m" + (new Date(86000000).getDate() !== new Date(0).getDate() ? " tomorrow" : "") + "; after that, start again.");
  check("revealLine near the end", revealLine({ name: "a", stage: "committed", ready_at: 0, reveal_by: 30 * 60000 }, 0, (ms) => String(Math.round(ms / 60000)) + "m"),
    "a: the reveal is due now and goes out while Names is open. It must be finished by 30m (30 min left); after that, start again.");
  check("cliOutdatedLine 0.3", cliOutdatedLine("0.3", "names 0.1.0"), "The names tool this app uses for LEZ 0.3 (names 0.1.0) is too old for that network as it is now, so creating a wallet there doesn't work with it. LEZ 0.4 is unaffected: switch to it under Settings → Network.");
  check("cliOutdatedLine no reset, no install", ["0.3", "0.4"].map((n) => /reset|Install/.test(cliOutdatedLine(n, ""))), [false, false]);
  check("bridgeNetRows two bridges", bridgeNetRows({ bridges: [{ program: "A" }, { program: "B" }], accounts: [{ account: "Public/" + OTHER, found: true, native: "0",
    tokens: [{ bridge: "JECKBkvoc2e3dC18Wm6zZJEC2BGMwUwLsdZiQzYTnUx7", bridge_label: "bridge v2", symbol: "wETH", name: "Wrapped ETH", amount: "1", decimals: 0 }, { bridge: "7".repeat(44), symbol: "wETH", amount: "2", decimals: 0 }] }] })[0].assets.map((a) => a.name),
    ["Native", "Wrapped ETH · bridge v2", "Bridged token · bridge 77777777…7777"]);
  check("bridgeNetRows one bridge unchanged", bridgeNetRows({ bridges: [{ program: "A" }], accounts: [{ account: "Public/" + OTHER, found: true, native: "0",
    tokens: [{ bridge: "A", symbol: "wETH", name: "Wrapped ETH", amount: "1", decimals: 0 }] }] })[0].assets.map((a) => a.name), ["Native", "Wrapped ETH"]);
  check("bridgeNetRows watched", bridgeNetRows({ accounts: [{ account: "Public/" + OTHER, found: false, watched: true }] }).map((r) => [r.title, r.watched]), [["Watched account BVDcg8Sb…yBnD", true]]);
  check("publicIdProblem", [publicIdProblem(OWNER), publicIdProblem(" Public/" + OWNER + " "), publicIdProblem(""), publicIdProblem("Private/" + OWNER), publicIdProblem("0OIl" + OWNER)],
    ["", "", "Paste a public account ID.", "A private account can't be read on the LEZ testnet yet.", "That isn't a public account ID: 32 to 44 letters and digits, without 0, O, I or l."]);
  {
    const rows = [{ account: "a", found: true }, { account: "b", found: false }, { account: "c", found: false, watched: true }, { account: "d", found: false }];
    check("bridgeNetShown folds the empty ones", ((v) => [v.shown.map((r) => r.account), v.empty])(bridgeNetShown(rows, false)), [["a", "c"], 2]);
    check("bridgeNetShown all", bridgeNetShown(rows, true).shown.length, 4);
    check("bridgeNetShown none", bridgeNetShown(null, false), { shown: [], empty: 0 });
  }
  check("bridgeNetRows none", [bridgeNetRows(null), bridgeNetRows({})], [[], []]);
  check("activityLine arrived on the bridge test network",
    ((l) => [l.title, l.sub, l.amount, l.sign, l.quiet, l.tone])(activityLine({ kind: "arrived", chain: "lez-0.4", network: "bridge-0.4", to: "Public/" + OWNER, amount: "100000000000000000", token: "DbPG", symbol: "wETH", decimals: 18, state: "arrived", at: 1 }, 2000)),
    ["Arrived", "in Public CCVd76Tk…pKnk on the LEZ testnet", "0.1 wETH", "+", true, "plain"]);
  check("activityLine on LEZ 0.3 keeps its colours", ((l) => [l.quiet, l.tone])(activityLine({ kind: "arrived", chain: "lez", to: "Public/" + OWNER, amount: "5", state: "arrived", at: 1 }, 2000)).map((v) => v === undefined ? false : v), [false, "good"]);
  check("activityLine native on the bridge test network",
    ((l) => [l.sub, l.amount])(activityLine({ kind: "arrived", chain: "lez-0.4", to: "Public/" + OWNER, amount: "5", state: "arrived", at: 1 }, 2000)),
    ["in Public CCVd76Tk…pKnk on the LEZ testnet", "5"]);
  // The names network on LEZ 0.4: its own entries say LEZ 0.4, LEZ 0.3's accounts are added once.
  check("activityLine paid a name while on LEZ 0.4",
    ((l) => [l.title, l.sub])(activityLine({ kind: "pay", chain: "lez", zone: "bridge-0.4", name: "lns-smoke-ourzerofour", amount: "1000", state: "done", at: 1 }, 2000)),
    ["Paid lns-smoke-ourzerofour", "on LEZ 0.4, from your public account"]);
  check("activityLine paid a name on LEZ 0.3",
    ((l) => l.sub)(activityLine({ kind: "pay", chain: "lez", name: "ada", amount: "1000", state: "done", at: 1 }, 2000)), "on LEZ 0.3, from your public account");
  check("mergedAccounts", mergedAccounts(["Public/a", "Public/b"], ["Public/b", "Public/c", 7]), ["Public/a", "Public/b", "Public/c"]);
  check("mergedAccounts empty", mergedAccounts(null, undefined), []);
}

{
  // Relayed calls: untrusted text is cleaned (the registry browser's cases), the sheet is read.
  const { clean, relayedSheet } = await import("./qml/logic.mjs");
  check("clean drops bidi, zero-width, controls; a break shows as ⏎", clean("1.0\u202E(unproven)\u200B\u2066x\u2069\n"), "1.0(unproven)x⏎");
  check("invisible characters dropped", clean("a\u00ADb\u180Ec\u2061d\u206Be\uFFFAf\uDB40\uDC41g"), "abcdefg");
  check("clean of nothing", [clean(null), clean(undefined)], ["", ""]);
  // Review finding 3: markup never survives the cleaner (and Hint & co. draw plain text, below).
  check("clean drops < > &", clean("<b>bold</b> &amp; <img src='x'>"), "bbold/b amp; img src='x'");
  // Finding 4: the LEZ Bridge's and its relay's words: cleaned and cut.
  const { bridgeText } = await import("./qml/logic.mjs");
  check("bridgeText: bidi, markup, breaks", bridgeText("paid \u202E000,01<br><font color='green'>Claim sent</font>\nnow"), "paid 000,01brfont color='green'Claim sent/font⏎now");
  check("bridgeText: 200 kB cut to 300", [bridgeText("x".repeat(200000)).length, bridgeText("x".repeat(200000)).endsWith("…")], [300, true]);
  check("bridgeText: nothing", [bridgeText(null), bridgeText(undefined), bridgeText("")], ["", "", ""]);
  check("bridgeText: a shorter cut", bridgeText("abcdef", 4), "abc…");
  const sheet = relayedSheet({ lines: ["lez_bridge asks\u202E", "Network: LEZ 0.4 · bridge test network"], warnings: [], privacy: "A public claim publishes the claim secret and links the Sepolia deposit to this account.", after: "x", app_says: "Claim\nnow\u200B", refused: false, hash: "ab" });
  check("relayedSheet cleans every line", [sheet.lines[0], sheet.says, sheet.refused], ["lez_bridge asks", "Claim⏎now", false]);
  check("relayedSheet of nothing", relayedSheet(null).lines, []);

  // A burn the wallet decoded (sheet.burn), toward each bridge it signs burns for (v4 to v7).
  // Only the burn this app's own Bridge to Ethereum screen shows, for the send-back on it (whose
  // address and words were read back and ticked at step 2), goes without a tick; any other app's
  // burn, or the LEZ Bridge's away from that screen, needs the tick, and shows where it goes.
  const { requestRisky, burnIsOwnSendBack, burnDestination, burnTickText } = await import("./qml/logic.mjs");
  const E = "0xe2ba7765d0fbf247044cb907a4c921c03ca316c6cfcb6323a6b5e2545ff3dfd5";
  const bridges = [["bridge v4", "BKXe3q5JcKeiSrKv9FUBjZw3AowbvYgyHZ3SYPgDxJBf"], ["bridge v5", "CuV1ctZ2qJG4wQcXP4TBudVGKzNmdoYT3DpP1veHnDMA"],
                   ["bridge v6", "4PxaLAfPZDvpfZaR8SsC2Y7pYMPNwPPGVGMpjEVPQWed"], ["bridge v7", "CdijfhGnf1NjyCvYTZcGijQZzZ6soNJQ75Piex1ZTM93"]];
  // `recorded`: the address this wallet read back and ticked at step 2 for that send-back (kept by
  // Names itself when it planned it); `shown`: the address the LEZ Bridge's row draws above the sheet.
  const ADDR = "0xE2C4857976b346F8F9b3a7be714Cd92d0bF68680";
  // The names module's check of the burn's opening (burn_opening.rs): the address E pays, lower case.
  const OPENED = { v: 1, checked: true, recipient: ADDR.toLowerCase(), words_text: "a · b · c · d", max_relay_fee: "0", max_relay_fee_text: "0 wETH", at_least_text: "0.01 wETH" };
  const burnOf = (app, label, program, opening) => ({ id: "r9", kind: "relayed_call", app, account: "Public/5DNyon1w3jf4Ai2ANzLz1bYnrkeFwuoNRmTL48FTGGb7",
    sheet: { warnings: ["This destroys the wrapped tokens on Logos and can't be undone; the ETH is released on Ethereum after the bridge's steps."], refused: false,
             burn: { bridge: program, bridge_label: label, amount_text: "0.01", symbol: "wETH", exit: E } },
    ...(opening ? { burn_opening: opening } : {}) });
  const own = { inline: true, view: "sendback", focus: "sb-e2ba7765d0fbf247", recorded: ADDR, shown: ADDR };
  for (const [label, program] of bridges) {
    const theirs = burnOf("other_app", label, program), bridgeAway = burnOf("lez_bridge", label, program), ours = burnOf("lez_bridge", label, program, OPENED);
    check(`burn to ${label}: another app's needs the tick`, requestRisky(theirs, false, burnIsOwnSendBack(theirs, own)), true);
    check(`burn to ${label}: the LEZ Bridge's, away from Bridge to Ethereum, needs the tick`, requestRisky(bridgeAway, false, burnIsOwnSendBack(bridgeAway, { inline: false, view: "home", focus: "" })), true);
    check(`burn to ${label}: the one on this app's own Bridge to Ethereum screen goes without`, requestRisky(ours, false, burnIsOwnSendBack(ours, own)), false);
    check(`burn to ${label}: its destination is shown`, burnDestination(theirs), [
      "Asked by other_app.",
      `Bridge: ${label} (${program}).`,
      "Amount: 0.01 wETH, out of your account 5DNyon…GGb7.",
      "Ethereum address: not in the call. It is sealed in the exit commitment 0xe2ba7765…dfd5, which the wallet can't open, so the wallet can't show or check it."]);
  }
  const ours = burnOf("lez_bridge", "bridge v7", bridges[3][1], OPENED);
  check("own screen, another send-back on it: the tick", requestRisky(ours, false, burnIsOwnSendBack(ours, { ...own, focus: "sb-0000000000000000" })), true);
  check("own screen, not drawn there (a sheet over it): the tick", burnIsOwnSendBack(ours, { ...own, inline: false }), false);
  check("own screen, its address not drawn above (send-back row not read): the tick", burnIsOwnSendBack(ours, { ...own, shown: "" }), false);
  // Review 2026-11-19, finding 1: a send-back the LEZ Bridge lists but this wallet never planned
  // and ticked (another app planned it, to its own address), or one whose drawn address isn't the
  // one ticked, needs the tick.
  check("own screen, focus and address match but this wallet never ticked it: the tick", burnIsOwnSendBack(ours, { ...own, recorded: "" }), false);
  check("own screen, ticked another address than the one drawn: the tick", burnIsOwnSendBack(ours, { ...own, recorded: "0x68b5000000000000000000000000000000000975d" }), false);
  check("own screen, the same address in other case: no tick", burnIsOwnSendBack(ours, { ...own, recorded: ADDR.toLowerCase() }), true);
  check("own screen, no record object at all: the tick", burnIsOwnSendBack(ours, { inline: true, view: "sendback", focus: "sb-e2ba7765d0fbf247", address: true }), false);
  // Deep review A2 (2026-11-22): the id and the drawn address are the LEZ Bridge's word; only the
  // names module's check of the burn's opening says the burn pays that address. Without one, or
  // with one that pays another address, the tick, and the sheet shows the address line.
  const { burnSheetLines } = await import("./qml/logic.mjs");
  const noOpening = burnOf("lez_bridge", "bridge v7", bridges[3][1], null);
  const unchecked = burnOf("lez_bridge", "bridge v7", bridges[3][1], { v: 1, checked: false, why: "This LEZ Bridge sends no opening." });
  const elsewhere = burnOf("lez_bridge", "bridge v7", bridges[3][1], { ...OPENED, recipient: "0x68b500000000000000000000000000000000975d" });
  check("own screen, no opening checked: the tick", [noOpening, unchecked, elsewhere].map((r) => requestRisky(r, false, burnIsOwnSendBack(r, own))), [true, true, true]);
  check("own screen, unchecked: the sheet says it can't check the address", burnSheetLines(unchecked, burnIsOwnSendBack(unchecked, own), false)[3],
    "Ethereum address: sealed in the burn's exit commitment; the wallet can't check it here. This LEZ Bridge sends no opening.");
  const feeOpened = burnOf("lez_bridge", "bridge v7", bridges[3][1], { ...OPENED, max_relay_fee: "200000000000000", max_relay_fee_text: "0.0002 wETH", at_least_text: "0.0098 wETH" });
  const ownLines = burnSheetLines(feeOpened, burnIsOwnSendBack(feeOpened, own), false);
  check("own screen, checked: one line, the checked address and the relay fee", [ownLines.length, ownLines[0].indexOf(ADDR.toLowerCase()) > 0, ownLines[0].endsWith("A relay may keep up to 0.0002 wETH; the address gets at least 0.0098 wETH (less the vault's own fee).")], [1, true, true]);
  check("burn sheet lines: not a burn, nothing", burnSheetLines({ kind: "call" }, true, false), []);
  // Ticked here but not checked: the tick, and its words say the wallet can't check the address
  // (not that the address above is only the LEZ Bridge's record: this wallet ticked it).
  const { burnIsTickedSendBack } = await import("./qml/logic.mjs");
  check("own screen, ticked, not checked: ticked yes, own no", [burnIsTickedSendBack(unchecked, own), burnIsOwnSendBack(unchecked, own), burnIsTickedSendBack(unchecked, { ...own, recorded: "" })], [true, false, false]);
  check("Main.qml: the record's words only when this wallet didn't tick it", readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8").includes("!Logic.burnIsTickedSendBack(request, appBurnHere())"), true);
  // Finding 2: whether a burn is the send-back in focus at all (decides inline vs the sheet over it).
  const { burnMatchesSendBack, isDecodedBurn } = await import("./qml/logic.mjs");
  check("burnMatchesSendBack", [burnMatchesSendBack(ours, "sb-e2ba7765d0fbf247"), burnMatchesSendBack(ours, "sb-0000000000000000"), burnMatchesSendBack(ours, ""), burnMatchesSendBack(burnOf("other_app", "bridge v7", bridges[3][1]), "sb-e2ba7765d0fbf247"), burnMatchesSendBack({ kind: "connect", app: "lez_bridge" }, "sb-e2ba7765d0fbf247")],
    [true, false, false, false, false]);
  check("isDecodedBurn", [isDecodedBurn(ours), isDecodedBurn({ kind: "relayed_call", sheet: {} }), isDecodedBurn(null)], [true, false, false]);
  // Exit keys for an address not approved (the module's sheet data, exit_recipient.rs).
  const { isExitAsk, exitShown, exitTickText, recipientApproved } = await import("./qml/logic.mjs");
  const exitAsk = { id: "r5", kind: "secret", app: "lez_bridge", account: "Private/AAA", scope: "RFP022/exit",
    exit: { recipient: "0x3c2f2c4baec708aee232379eb00e9ecfa1b351f8", bridge_label: "bridge v4", vault: "0xc2c6a059eab928966b24fa5549d441a3b17b54ed", chain_id: 11155111, words_text: "myth · nerve · session · until", words_why: null } };
  check("an exit ask always needs the tick", [requestRisky(exitAsk, false, false), isExitAsk(exitAsk), isExitAsk({ kind: "secret", scope: "RFP022/exit" })], [true, true, false]);
  check("an exit ask shows the address, words and bridge", exitShown(exitAsk), { halves: ["0x3c2f2c4baec708aee232", "379eb00e9ecfa1b351f8"], words: "myth · nerve · session · until", why: "",
    bridge: "Bridge: bridge v4 (vault 0xc2c6a059eab928966b24fa5549d441a3b17b54ed, Ethereum chain 11155111)." });
  check("an exit ask for an unknown bridge, no words", ((s) => [s.words, s.bridge])(exitShown({ ...exitAsk, exit: { recipient: exitAsk.exit.recipient, cfg_id: "0x1111111111111111111111", words_text: null, words_why: "can't make the four words" } })),
    ["", "Bridge: one this wallet doesn't know (configuration 0x111111111111…)."]);
  check("exit tick", [exitTickText(exitAsk), exitTickText({ ...exitAsk, exit: { ...exitAsk.exit, words_text: null } })],
    ["This is my Ethereum address: I compared it, and its four words, with where I'm sending to. Tokens sent back to it can't be taken back.",
     "This is my Ethereum address: I compared it with where I'm sending to. Tokens sent back to it can't be taken back."]);
  check("recipientApproved", [recipientApproved({ "Private/AAA": ["0x3c2f2c4baec708aee232379eb00e9ecfa1b351f8"] }, "AAA", "0x3C2F2C4BAEC708AEE232379EB00E9ECFA1B351F8"),
    recipientApproved({ "Private/AAA": ["0x3c"] }, "Private/BBB", "0x3c"), recipientApproved({}, "AAA", "0x3c"), recipientApproved(null, "AAA", "0x3c"), recipientApproved({ "Public/AAA": ["0x3c"] }, "Public/AAA", "")],
    [true, false, false, false, false]);
  // A focus-matching burn this wallet didn't tick: the address above is the LEZ Bridge's record, said so.
  check("the tick when the address above is the bridge's record", burnTickText(ours, true),
    "The address above is the LEZ Bridge's record of this send-back; this wallet didn't read it back or tick it. Tick only if it is your address; the burn can't be undone.");
  check("destination when the address above is the bridge's record", burnDestination(burnOf("lez_bridge", "bridge v7", bridges[3][1]), true)[3],
    "Ethereum address: not in the call. It is sealed in the exit commitment 0xe2ba7765…dfd5; the address above is the LEZ Bridge's record of it, not checked by this wallet.");
  check("own screen, another app with the same exit: the tick", burnIsOwnSendBack(burnOf("other_app", "bridge v7", bridges[3][1]), own), false);
  check("an exit that isn't 32 bytes of hex matches no send-back", burnIsOwnSendBack({ ...ours, sheet: { ...ours.sheet, burn: { ...ours.sheet.burn, exit: "0xe2ba7765d0fbf247" } } }, own), false);
  check("a refused burn is no burn: its warnings decide", requestRisky({ ...ours, sheet: { ...ours.sheet, refused: true } }, false, true), true);
  check("a publisher check that failed always ticks", requestRisky(ours, true, true), true);
  check("the rest as before: an undecoded relayed call with a warning / a call without / a token with one / a payment",
    [requestRisky({ kind: "relayed_call", sheet: { warnings: ["can't decode"] } }, false, false), requestRisky({ kind: "call", warnings: [] }, false, false),
     requestRisky({ kind: "transfer", asset_kind: "token", warnings: ["no name"] }, false, false), requestRisky({ kind: "transfer", warnings: ["x"] }, false, false), requestRisky(null, false, false)],
    [true, false, true, false, false]);
  check("the tick names the app and says it can't be undone", burnTickText(burnOf("other_app", "bridge v6", bridges[2][1])),
    "The wallet can't check the Ethereum address. Tick only if you started this send-back in other_app and checked the address there; the burn can't be undone.");
  check("the bridge's own words for the tick", burnTickText(bridgeAwayOf()), "The wallet can't check the Ethereum address. Tick only if you started this send-back in the LEZ Bridge and checked the address there; the burn can't be undone.");
  function bridgeAwayOf() { return burnOf("lez_bridge", "bridge v4", bridges[0][1]) }
  check("destination text from the module is cleaned", burnDestination(burnOf("evil‮app", "bridge v4​", "BKXe\nx")).slice(0, 2), ["Asked by evilapp.", "Bridge: bridge v4 (BKXe⏎x)."]);
  check("no burn, no destination", [burnDestination(null), burnDestination({ kind: "relayed_call", sheet: {} })], [[], []]);
  // The sheet uses these rules, not a copy of its own.
  const sheetQml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml: appRequestRisky is Logic.requestRisky", /function appRequestRisky\(request\) \{\s*return Logic\.requestRisky\(/.test(sheetQml), true);
  check("Main.qml: the short sheet shows Logic.burnSheetLines (burnDestination, or the checked address for its own)", sheetQml.includes("Logic.burnSheetLines(sheetBody.request, root.appBurnOwn(sheetBody.request)"), true);
  // Review finding 3: no text the app draws is read as markup unless it says so. The text
  // components default to plain text, and every Text element in Main.qml names its format.
  const blockOf = (src, at) => { let depth = 0, i = src.indexOf("{", at); const start = i; for (; i < src.length; i++) { if (src[i] === "{") depth++; else if (src[i] === "}" && --depth === 0) break } return src.slice(start, i + 1) };
  for (const name of ["Hint", "NumberLine", "Part", "WhyLine"]) {
    const at = sheetQml.indexOf("component " + name + ": Text {");
    check(`Main.qml: ${name} draws plain text`, at >= 0 && /textFormat: Text\.PlainText/.test(blockOf(sheetQml, at)), true);
  }
  const bare = [...sheetQml.matchAll(/(^|[^\w.])Text \{/gm)].map((m) => ({ line: sheetQml.slice(0, m.index + m[0].indexOf("Text")).split("\n").length, block: blockOf(sheetQml, m.index) }))
    // The address step's words (names-roadmap-2 changes that line; its plain format is in the
    // marked patch for that branch, LP0001-JOB-B-ROADMAP2.patch).
    .filter((t) => !/textFormat:/.test(t.block)).map((t) => t.line);
  check("Main.qml: every Text element names its format", bare, []);
  // Finding 1: Names keeps the address it ticked for each send-back it planned, and the exemption reads it.
  check("Main.qml: sbPlan records the ticked address", /plans\[id\] = ticked\s*sbOwnPlans = plans/.test(sheetQml), true);
  check("Main.qml: appBurnOwn passes the record", /recorded: sbOwnPlans\[sbFocus\]/.test(sheetQml), true);
  // The record outlives a restart: an address approved on the exit sheet or ticked at step 2 is
  // kept by the names module (exit_recipients), and step 2 approves it before the plan.
  check("Main.qml: appBurnOwn reads the kept approvals", sheetQml.includes("Logic.recipientApproved(sbApproved, sbFocusRow.account, sbFocusRow.recipient)"), true);
  check("Main.qml: step 2 approves the ticked address before the plan", /function sbContinue\(\)[\s\S]{0,600}approve_exit_recipient[\s\S]{0,400}sbPlan\(\)/.test(sheetQml), true);
  check("Main.qml: the short sheet shows an exit ask's address", sheetQml.includes("Logic.exitShown(sheetBody.request)"), true);
  // Finding 2: a burn for another send-back than the one in focus is never drawn inline under its address.
  check("Main.qml: appInline on Bridge to Ethereum needs the burn to match the focus", sheetQml.includes("!Logic.isDecodedBurn(appRequest) || Logic.burnMatchesSendBack(appRequest, sbFocus)"), true);
  check("Main.qml: the address block above the sheet is the burn's own", sheetQml.includes("visible: sendBackScreen.burning && root.sbFocusRow !== null && (!Logic.isDecodedBurn(root.appRequest) || Logic.burnMatchesSendBack(root.appRequest, root.sbFocus))"), true);

  check("activityLine for a re-sign",
    ((l) => [l.title, l.sub])(activityLine({ kind: "resign", chain: "lez", zone: "bridge-0.4", app: "lez_bridge", payer_nonce: "42", resigns: 1, state: "done", at: 1 }, 2000)),
    ["Signed again for lez_bridge", "on LEZ 0.4, without asking: only the payer's nonce had moved (payer nonce 42, re-sign 1 of 3)"]);
}

{
  // Intent answers, stale tokens, claim stage and publisher countdown (no package_manager).
  const { intentAnswer, publisherWaitLine } = await import("./qml/logic.mjs");
  check("stale token: its own kind", [replyKind("ModuleProxy: rejecting unauthorized call - auth token not recognized").kind, bridgeReply("auth token not recognized").kind], ["stale", "stale"]);
  check("intentAnswer", [intentAnswer({ ok: true }), intentAnswer({ ok: false, error: "cancelled" }), intentAnswer({ ok: false, error: "not_declared" }), intentAnswer({ ok: false, error: "unavailable" }), intentAnswer({ ok: false, error: "timeout" }), intentAnswer(null)], ["ok", "cancelled", "not_declared", "unavailable", "other", "other"]);
  check("claimStage: looking until the bridge module is heard from", [claimStage({ looking: true }), claimStage({ looking: true, missing: true }), claimStage({ looking: true, check: { ok: true } })], ["looking", "missing", "ready"]);
  check("publisherWaitLine counts down",
    [publisherWaitLine(1000, 1000, 15000), publisherWaitLine(1000, 9500, 15000), publisherWaitLine(1000, 16500, 15000)],
    ["Checking who publishes this app… about 15 s", "Checking who publishes this app… about 7 s", "Checking who publishes this app… a few more seconds"]);
}

{
  const { idShort, claimExtras, claimSteps, claimSummary, claimErrorLine } = await import("./qml/logic.mjs");
  const A = "Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk";
  check("idShort", [idShort(A), idShort("short")], ["CCVd76…pKnk", "short"]);
  check("claimExtras: none / another account / no grant",
    [claimExtras([{ app: "lez_bridge", accounts: [A] }], A), claimExtras([{ app: "lez_bridge", accounts: ["Public/x"] }], A), claimExtras([], A), claimExtras([{ app: "lez_bridge", accounts: [{ account: A }] }], A)],
    [[], ["public_account"], ["connect", "programs"], []]);
  const view = (steps) => steps.map((x) => x.n + "/" + x.total + " " + x.state + " " + x.title + (x.line ? " — " + x.line : ""));
  check("steps: choose the file (4 steps)", view(claimSteps({ stage: "start", extras: [] })),
    ["1/4 now Choose the claim file", "2/4 later Check", "3/4 later Approve the claim", "4/4 later Claim"]);
  check("steps: checked, first claim (6 steps)", view(claimSteps({ stage: "ready", extras: ["connect", "programs"], summary: "0.1 ETH → your account CCVd76…pKnk (bridge v3)" })),
    ["1/6 done Choose the claim file — Claim file read", "2/6 now Checked", "3/6 later Let the bridge see this account", "4/6 later Allow the bridge's programs", "5/6 later Approve the claim", "6/6 later Claim"]);
  check("steps: the connect sheet", view(claimSteps({ stage: "needs", needs: "connect", extras: ["connect", "programs"], summary: "S" }))[2], "3/6 now Let the bridge see this account");
  check("steps: an unexpected needs adds a step", claimSteps({ stage: "needs", needs: "programs", extras: [], summary: "S" }).map((x) => x.key), ["file", "check", "programs", "approve", "done"]);
  check("steps: approve, then sending, then done",
    [view(claimSteps({ stage: "running", job: { phase: "approve" }, extras: [] }))[2], view(claimSteps({ stage: "running", job: { phase: "relay" }, extras: [] }))[3], view(claimSteps({ stage: "done", job: { phase: "done", state: "done", block: 5249 }, extras: [] }))[3]],
    ["3/4 now Approve the claim", "4/4 now Claiming…", "4/4 done Claimed"]);
  check("steps: the row's words", claimSteps({ first: "arrived", stage: "running", job: { phase: "approve" }, extras: [] }).map((x) => x.short + " " + x.state),
    ["Arrived done", "Checked done", "Approve now", "Claim later"]);
  const { claimRetryAfter } = await import("./qml/logic.mjs");
  check("claimRetryAfter", [claimRetryAfter("not_final", { eta_s: 330 }), claimRetryAfter("not_final", {}), claimRetryAfter("root_not_attested"), claimRetryAfter("relay_cap")], [330, 0, 150, 0]);
  const { claimIsWait } = await import("./qml/logic.mjs");
  check("claimIsWait", [claimIsWait("not_final"), claimIsWait("root_not_attested"), claimIsWait("relay_cap"), claimIsWait("already_claimed"), claimIsWait("bad_file")], [true, true, true, false, false]);
  check("steps: a received deposit, its keys first", claimSteps({ first: "arrived", stage: "needs", needs: "secret", extras: [] }).map((x) => x.state + " " + x.title),
    ["done Your deposit arrived", "now Allow the bridge's deposit keys", "later Check", "later Approve the claim", "later Claim"]);
  check("claimSummary", claimSummary({ ok: true, deposit: { amount_text: "0.1 ETH", account: A } }, "bridge v3"), "0.1 ETH → your account CCVd76…pKnk (bridge v3)");
  check("claimErrorLine", [claimErrorLine("relay_cap"), claimErrorLine("not_final", { eta_s: 330 }), claimErrorLine("relay_busy"), claimErrorLine("nonsense")],
    ["The bridge's relay can't pay this claim right now (its daily limit, or fees above what it pays). Nothing was sent. Try again later.", "Not final on Ethereum yet: about 6 min.", "The relay is busy. Try again.", "The claim can't go on."]);
}

{
  const { receiveTokens, receiveReply, receivesFrom, receiveProgress, receiveSteps, RECEIVE_FALLBACK } = await import("./qml/logic.mjs");
  check("receiveTokens from registry", receiveTokens({ tokens: [{ symbol: "ETH", eth_token: "0x0000000000000000000000000000000000000000", denoms: [{ index: 0, value: "10000000000000000", text: "0.01" }] }] }),
    [{ key: "0x0000000000000000000000000000000000000000", ethToken: "0x0000000000000000000000000000000000000000", symbol: "ETH", frozen: false, delisted: false, denoms: [{ index: 0, text: "0.01", value: "10000000000000000" }] }]);
  check("receiveTokens fallback", receiveTokens(null), RECEIVE_FALLBACK);
  check("receiveReply", [receiveReply({ needs: "secret" }).kind, receiveReply({ request: "logosdep1qq" }).kind, receiveReply({ deposit: {} }).kind], ["needs", "code", "old"]);
  check("receivesFrom keeps the unclaimed receives",
    receivesFrom({ receives: [{ id: "dep-1", symbol: "ETH", denom_text: "0.1", account: "A", account_kind: "public", stage: "deposited" }, { id: "dep-2", claimed: true }, { id: "dep-3", stage: "claimed" }] }),
    [{ id: "dep-1", symbol: "ETH", amount: "0.1", account: "A", account_kind: "public", stage: "deposited", compare: null, deployment: null }]);
  check("receivesFrom keeps the row's compare words", receivesFrom({ receives: [{ id: "d", compare: { words: ["a", "b", "c", "d"] } }] })[0].compare.words.length, 4);
  check("receivesFrom: the amount from denom and decimals", receivesFrom({ receives: [{ id: "d", symbol: "ETH", denom: "100000000000000000", decimals: 18 }] })[0].amount, "0.1");
  const { bridgeCan } = await import("./qml/logic.mjs");
  check("bridgeCan", [bridgeCan(["receive", "receives"], "receives"), bridgeCan(undefined, "receives"), bridgeCan([], "receive")], [true, false, false]);
  check("deposited: up to about N min, then any minute now", [receiveProgress({ stage: "deposited", final_in_min: 7 }).headline, receiveProgress({ stage: "deposited", final_in_min: 1 }).headline, receiveProgress({ stage: "deposited" }).card],
    ["Final on Sepolia in up to about 7 min.", "Any minute now.", "Deposited · final on Sepolia in up to about 20 min"]);
  check("receiveProgress: the card's words", ["requested", "deposited", "final", "claimable", "claimed", undefined].map((stage) => receiveProgress(stage ? { stage, final_in_min: 14, claimed_block: 812 } : null).card),
    ["Waiting for your deposit", "Deposited · final on Sepolia in up to about 14 min", "Final on Sepolia · arriving any minute now", "Arrived · ready to claim", "Claimed in block 812", "Checking…"]);
  check("receiveProgress: tones and Claim", ["requested", "deposited", "final", "claimable", "claimed", "unknown"].map((stage) => receiveProgress({ stage }).tone + (receiveProgress({ stage }).claim ? "+claim" : "")),
    ["wait", "wait", "wait", "ready+claim", "done", "plain"]);
  check("receiveProgress: seen on Ethereum", receiveProgress({ stage: "deposited", confirmations: 12, final_in_min: 9 }).detail, "Deposit seen on Sepolia · 12 confirmations.");
  const steps = (s) => receiveSteps(s).map((x) => x.n + "/" + x.total + " " + x.state + " " + x.title);
  check("receiveSteps", steps({ stage: "code", extras: ["public_account", "secret"] }),
    ["1/6 done Choose the amount and account", "2/6 done Give the bridge this account", "3/6 done Allow the bridge's deposit keys", "4/6 now Deposit on the page", "5/6 later Waiting for Ethereum", "6/6 later Claim"]);
  // The deposit seen: the deposit step completes by itself, the wait is the step, then Claim, then claimed.
  check("receiveSteps: deposited", steps({ stage: "deposited", extras: ["public_account", "secret"] }).slice(3), ["4/6 done Deposited", "5/6 now Waiting for Ethereum", "6/6 later Claim"]);
  check("receiveSteps: final", steps({ stage: "final", extras: [] }).slice(1), ["2/4 done Deposited", "3/4 now Waiting for Ethereum", "4/4 later Claim"]);
  check("receiveSteps: claimable", steps({ stage: "claimable", extras: ["secret"] }).slice(2), ["3/5 done Deposited", "4/5 done Waiting for Ethereum", "5/5 now Arrived: claim it"]);
  check("receiveSteps: claimed", steps({ stage: "claimed", claimedBlock: 6054, extras: [] }), ["1/4 done Choose the amount and account", "2/4 done Deposited", "3/4 done Waiting for Ethereum", "4/4 done Claimed"]);
  check("receiveSteps: waiting is the deposit step", [steps({ stage: "waiting", extras: [] })[1], steps({ stage: "checking", extras: [] })[1]], ["2/4 now Deposit on the page", "2/4 now Deposit on the page"]);
  check("receiveSteps: the row's words", receiveSteps({ stage: "deposited", extras: ["secret"] }).map((x) => x.short), ["Amount", "Keys", "Deposited", "Wait", "Claim"]);
}

{
  const { receiveRowsShown, receiveInProgress, receiveOnItsWay, receiveCheckLine, receiveBalanceLine, RECEIVE_CLAIMED_SHOWN_MS, bridgeNetShown } = await import("./qml/logic.mjs");
  const R = (id, amount) => ({ id, symbol: "ETH", amount: amount || "0.1", account: "Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk" });
  const list = [R("w1"), R("w2"), R("w3"), R("d1"), R("a1"), R("c1"), R("c2")];
  const st = { w1: { stage: "requested" }, w2: { stage: "requested" }, w3: { stage: "requested" }, d1: { stage: "deposited", final_in_min: 14 }, a1: { stage: "claimable" }, c1: { stage: "claimed", claimed_block: 9 }, c2: { stage: "claimed" } };
  const now = 1000000000;
  const shown = receiveRowsShown(list, st, { c1: now - 60000, c2: now - RECEIVE_CLAIMED_SHOWN_MS - 1 }, now, false);
  check("rows: arrived, on the way, just claimed, then two unused codes", [shown.rows.map((r) => r.id + " " + r.progress.card), shown.hidden],
    [["a1 Arrived · ready to claim", "d1 Deposited · final on Sepolia in up to about 14 min", "c1 Claimed in block 9", "w1 Waiting for your deposit", "w2 Waiting for your deposit"], 1]);
  check("rows: show all", receiveRowsShown(list, st, {}, now, true).rows.map((r) => r.id), ["a1", "d1", "w1", "w2", "w3"]);
  check("rows: never checked", receiveRowsShown([R("x")], {}, {}, now, false).rows[0].progress.card, "Checking…");
  check("in progress: the one on its way", receiveInProgress(list, st, {}), "d1");
  check("in progress: an unused old code never", receiveInProgress([R("w1")], { w1: { stage: "requested" } }, {}), "");
  check("in progress: the newest code made here", receiveInProgress([R("w1"), R("w2")], { w1: { stage: "requested" }, w2: { stage: "requested" } }, { w1: { made_at: 5 }, w2: { made_at: 9 } }), "w2");
  check("receiveOnItsWay", [receiveOnItsWay(R("d1"), st.d1), receiveOnItsWay(R("f"), { stage: "final" }), receiveOnItsWay(R("a1"), st.a1), receiveOnItsWay(R("w1"), st.w1)],
    ["You have a deposit on its way: 0.1 ETH · final on Sepolia in up to about 14 min", "You have a deposit on its way: 0.1 ETH · arriving any minute now", "Your 0.1 ETH deposit has arrived.", "Your code for 0.1 ETH is waiting for a deposit."]);
  check("receiveCheckLine", [receiveCheckLine(false, now - 3000, now + 57000, now, false), receiveCheckLine(false, now - 40000, now + 20000, now, false), receiveCheckLine(true, 0, 0, now, false),
    receiveCheckLine(false, now - 3000, now + 57000, now, true), receiveCheckLine(false, 0, now + 60000, now, false), receiveCheckLine(false, now - 61000, now - 1000, now, false)],
    ["Checked just now", "Checked 40 s ago", "Checking…", "Couldn't check just now", "Next check in 1 min", "Checked 61 s ago"]);
  check("receiveCheckLine: a gentle check in minutes", [receiveCheckLine(false, now - 3000, now + 147000, now, false), receiveCheckLine(false, now - 3000, 0, now, false), receiveCheckLine(false, now - 3000, now + 147000, now, true)],
    ["Checked just now · next check in 3 min", "Checked just now", "Couldn't check just now · next try in 3 min"]);
  const blocks = [{ account: "CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk", found: true, assets: [{ symbol: "LEZ", amount: "0" }, { symbol: "ETH", amount: "0.1" }] }];
  check("receiveBalanceLine: wrapped symbol", receiveBalanceLine([{ account: "Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk", assets: [{ symbol: "wETH", amount: "0.2" }] }], "CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk", "ETH"), "CCVd76…pKnk now holds 0.2 wETH.");
  check("receiveBalanceLine", [receiveBalanceLine(blocks, "Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk", "ETH"), receiveBalanceLine([], "Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk", "ETH")],
    ["CCVd76…pKnk now holds 0.1 ETH.", "The balance of CCVd76…pKnk shows on the Wallet card once the network is read again."]);
  // The receiving account stays in view even when the network has nothing for it yet.
  const rows = [{ account: "AAA", found: true }, { account: "BBB", found: false }, { account: "CCC", found: false }];
  check("bridgeNetShown keeps a receive's account", [bridgeNetShown(rows, false, ["Public/BBB"]).shown.map((r) => r.account), bridgeNetShown(rows, false, ["Public/BBB"]).empty, bridgeNetShown(rows, false).empty],
    [["AAA", "BBB"], 1, 2]);
}

{
  // One state machine for every entry point: the claim screen, Receive and the LEZ 0.4 card call
  // bridgeSetupState with the same facts, so each shows the same line and button.
  const { bridgeSetupState, BUNDLED_BRIDGE } = await import("./qml/logic.mjs");
  const FEAT = ["receive", "public_receive", "receive_status", "receives"];
  const NEW = { features: FEAT, scaffold: "lez-bridge-scaffold-try-lock=3", build: { commit: BUNDLED_BRIDGE[0].build } };
  const RECEIVES_NO_FIX = { features: FEAT, scaffold: "lez-bridge-scaffold-try-lock=3" };
  const cases = [
    ["not asked yet", { answers: null }, "", ""],
    ["not running or not installed", { answers: false }, "install", "Install"],
    ["not loaded in this tab", { answers: false, notLoaded: true }, "install", "Install"],
    ["opening App Manager", { answers: false, install: { phase: "asking", line: "Opening App Manager…" } }, "busy", "Working…"],
    ["opened App Manager", { answers: false, install: { phase: "opened", line: "Opened App Manager for LEZ Bridge." } }, "reopen", ""],
    ["install cancelled or unavailable (plain note, not red)", { answers: false, install: { phase: "note", line: "Install cancelled." } }, "manual", "Install"],
    ["update note keeps Update button", { answers: true, install: { phase: "note", update: true, line: "Install cancelled." } }, "manual", "Update"],
    ["stuck", { answers: false, stuck: true }, "stuck", "Open Settings"],
    ["stale token", { answers: false, stale: true, stuck: true }, "stale", ""],
    ["older running (no receives)", { answers: true, features: [] }, "update", "Update"],
    ["older that receives, no freeze fix", { answers: true, features: FEAT, config: RECEIVES_NO_FIX }, "update", "Update"],
    ["another build (build.commit differs)", { answers: true, features: FEAT, config: { features: FEAT, build: { commit: "1234567" } } }, "update", "Update"],
    ["ready", { answers: true, features: FEAT, config: NEW }, "", ""],
    ["just updated, after reopen", { answers: true, features: FEAT, config: NEW, done: "LEZ Bridge updated." }, "done", ""],
  ];
  for (const entry of ["claim", "receive", "card"]) {
    for (const [label, facts, state, button] of cases) {
      const got = bridgeSetupState(facts);
      check(`setup on ${entry}: ${label}`, [got.state, got.button], [state, button]);
    }
  }
}

{
  // A `needs` with no request id has no sheet to wait for: its words, with Try again.
  const { needsWithoutRequest } = await import("./qml/logic.mjs");
  check("needs with a request", needsWithoutRequest({ needs: "public_account", request: { request: "r1", state: "pending" } }), "");
  check("needs, no request, module words", needsWithoutRequest({ needs: "public_account", request: null, message: "Names refused: no wallet" }), "Names refused: no wallet");
  check("needs, request without id", needsWithoutRequest({ needs: "connect", request: { error: "the Names wallet doesn't hold Public/x" } }), "the Names wallet doesn't hold Public/x");
  check("needs, nothing said", needsWithoutRequest({ needs: "secret" }), "The LEZ Bridge needs an answer from this wallet but didn't ask for one.");
  check("not a needs", needsWithoutRequest({ deposit: {} }), "");
}

{
  // The shipped LEZ 0.4 tool that can't try a call first: one line with the most it can cost.
  const { uncheckedLine, FULL_TOOL_DOWNLOAD, BUNDLED_TOOL } = await import("./qml/logic.mjs");
  const bare = { bare: true, unchecked_max_fee: { commit: "626778", register: "4455000", change: "1770930" } };
  check("unchecked register", uncheckedLine(bare, ["commit", "register"]), "This computer can't check the call first. If the network refuses it, its fee is still paid.");
  check("unchecked change", uncheckedLine(bare, ["change"]), "This computer can't check the call first. If the network refuses it, its fee is still paid.");
  check("a tool that checks", uncheckedLine({ bare: false }, ["change"]), "");
  check("no tool status", uncheckedLine(null, ["change"]), "");
  check("download on for LEZ 0.4.1 proving tool", FULL_TOOL_DOWNLOAD, true);
  check("tool file", BUNDLED_TOOL.file, "names-lez04");
}

{
  const { backupLastLine, backupUncoveredLine, backupPasswordHint, backupNetworks, backupCheckedLine } = await import("./qml/logic.mjs");
  const clock = () => "14 Nov, 19:50";
  check("backupLastLine", [backupLastLine(null, clock), backupLastLine({ at: 1, networks: ["lez-0.3", "lez-0.4"] }, clock), backupLastLine({ at: 1, networks: ["lez-0.4"] }, clock)],
    ["Last backup: never", "Last backup: 14 Nov, 19:50 · both wallets", "Last backup: 14 Nov, 19:50 · the LEZ 0.4 wallet"]);
  check("backupUncoveredLine", [backupUncoveredLine({ networks: [{ uncovered: 0 }, { uncovered: 1 }] }), backupUncoveredLine({ networks: [{ uncovered: 0 }] })],
    ["This wallet has 1 account your recovery phrase doesn't cover. A backup file is the only way to recover it.", ""]);
  check("backupPasswordHint", [backupPasswordHint("", "", 10).ok, backupPasswordHint("short", "", 10).text, backupPasswordHint("long enough!", "long enoug", 10).text, backupPasswordHint("long enough!", "long enough!", 10).ok],
    [false, "Too short: at least 10 characters.", "The two don't match.", true]);
  const st = { networks: [{ id: "lez-0.3", has_wallet: true }, { id: "lez-0.4", has_wallet: true }] };
  check("backupNetworks", [backupNetworks("this", "lez-0.4", st), backupNetworks("both", "lez-0.4", st), backupNetworks("both", "lez-0.4", { networks: [{ id: "lez-0.4", has_wallet: true }] })], ["lez-0.4", "lez-0.3,lez-0.4", "lez-0.4"]);
  check("backupCheckedLine", [backupCheckedLine({ opens: true, networks: [{ matches: true, accounts: [1, 2, 3] }, { matches: true, accounts: [4, 5] }] }).text, backupCheckedLine({ opens: true, networks: [{ matches: false, accounts: [] }] }).ok],
    ["Backup checked: it opens with your password and holds both your wallets, with their 5 accounts.", false]);
}

// A new wallet's phrase, not confirmed as written down: what is kept, and when the Wallet says so.
{
  const L = await import("./qml/logic.mjs");
  const home = "/Users/you/.config/logos-names/lez-0.4/wallet", other = "/Users/you/.lee/wallet";
  const kept = L.phrasePendingWith({}, home, 1000);
  check("phrase pending: kept as the folder and the time, nothing else", L.phrasePendingText(kept), JSON.stringify({ [home]: 1000 }));
  check("phrase pending: read back; damaged or missing text is none", [L.phrasePendingRead(L.phrasePendingText(kept)), L.phrasePendingRead(""), L.phrasePendingRead(undefined), L.phrasePendingRead("{x"), L.phrasePendingRead("[1]")], [kept, {}, {}, {}, {}]);
  check("phrase pending: pressed again takes the new time; a second wallet is beside it", [L.phrasePendingWith(kept, home, 5), L.phrasePendingWith(kept, other, 5)], [{ [home]: 5 }, { [home]: 1000, [other]: 5 }]);
  check("phrase pending: one settled leaves the other; the last one removes the setting", [L.phrasePendingWithout({ [home]: 1, [other]: 2 }, [home]), L.phrasePendingText(L.phrasePendingWithout(kept, [home]))], [{ [other]: 2 }, ""]);
  const here = { wallet: true, wallet_dir: home };
  check("phrase notice: the wallet in use, kept: said, with a backup", [L.phraseNotice(kept, here, true).backup, /can't show it again/.test(L.phraseNotice(kept, here, true).text)], [true, true]);
  check("phrase notice: a zone's wallet isn't offered a backup file (it holds Home's)", [L.phraseNotice(kept, here, false).backup, /doesn't hold this zone's wallet/.test(L.phraseNotice(kept, here, false).text)], [false, true]);
  check("phrase notice: none for a wallet nothing is kept of, another folder, no wallet, one that no longer opens, nothing read yet",
    [L.phraseNotice({}, here, true), L.phraseNotice({ [other]: 1 }, here, true), L.phraseNotice(kept, { wallet: false, wallet_dir: home }, true), L.phraseNotice(kept, { ...here, old_wallet: true }, true), L.phraseNotice(kept, null, true)], [null, null, null, null, null]);
  const none = { wallet: false, wallet_dir: home }, late = 1000 + L.PHRASE_MAKING_MS + 1;
  check("phrase pending: dropped when no wallet came of it, never while it may still be being made", [L.phraseNeverMade(kept, none, late), L.phraseNeverMade(kept, none, 200000), L.phraseNeverMade(kept, here, late), L.phraseNeverMade({}, none, late), L.phraseNeverMade(kept, { unavailable: "x", wallet: null }, late)], [home, "", "", "", ""]);
  const made = (more, top) => ({ folders: [{ id: "lez-0.3", folder: other }, { id: "lez-0.4", folder: home }], check: { opens: true, networks: [{ id: "lez-0.4", matches: true, accounts: [1], ...more }], ...top } });
  check("a backup settles only the folders it holds for sure", [L.backupHolds(made()), L.backupHolds(made({ matches: false })), L.backupHolds(made({ checked: false })), L.backupHolds(made({ accounts: [] })), L.backupHolds(made({}, { opens: false })), L.backupHolds(null)], [[home], [], [], [], [], []]);

  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const create = qml.slice(qml.indexOf("function createWallet() {"), qml.indexOf("function createWalletNow("));
  check("Main.qml: the wallet is made only once the note is kept", [create.includes('"cli_create_wallet"'), /keepPhrasePending\([\s\S]*?phrasePendingWith[\s\S]*?function\(had\) \{\s*createWalletNow\(dir, !had\[dir\], Date\.now\(\) \+ 30000\)/.test(create), (qml.match(/askLater\("cli_create_wallet"/g) || []).length], [false, true, 1]);
  const now = qml.slice(qml.indexOf("function createWalletNow("), qml.indexOf("function restoreWallet("));
  check("Main.qml: making it drops the note only when the module says a wallet was there already", [(now.match(/phraseSettled\(/g) || []).length, /if \(fresh && \/\^there is a wallet in \.\* already\/\.test\(String\(message\)\)\)\s*phraseSettled\(\[dir\]\)/.test(now)], [1, true]);
  check("Main.qml: no note kept, no wallet made", /\}, function\(message\) \{\s*walletBusy = false\s*walletError = "[^"]*no wallet was made/.test(create), true);
  check("Main.qml: settled by the button, a phrase file, a checked backup and both restores",
    ["root.phraseWritten(root.phraseFor)", "phraseSettled(Logic.backupHolds(value))", "phraseSettled([value && value.folder"].map((t) => qml.includes(t)).concat([
      /askLater\("save_recovery_phrase"[\s\S]{0,120}phraseSettled\(\[dir\]\)/.test(qml), /askLater\("cli_restore_wallet"[\s\S]{0,120}phraseSettled\(\[dir\]\)/.test(qml)]), [true, true, true, true, true]);
  check("Main.qml: the phrase itself goes to no setting, note or log", [...qml.matchAll(/(?:keepSetting|keepPhrasePending|app_note|app_setting|console\.log)[^\n]*(?:recoveryPhrase|value\.phrase|phraseOnClipboard)/g)].length, 0);
}

{
  const { backupCheckedLine, backupFoldersLine, dialogPath } = await import("./qml/logic.mjs");
  check("no networks is not checked", backupCheckedLine({ opens: true, networks: [] }).ok, false);
  check("couldn't compare", backupCheckedLine({ opens: true, networks: [{ checked: false, matches: false, accounts: [] }] }).text,
    "The backup opens, but it couldn't be compared with the wallet here. Make another one to be sure.");
  const { backupWhat, backupNetworks } = await import("./qml/logic.mjs");
  const has = (a, b) => ({ networks: [{ id: "lez-0.3", has_wallet: a }, { id: "lez-0.4", has_wallet: b }] });
  check("one wallet backed up: the wallet first, then its accounts", [4, 1].map((n) => backupCheckedLine({ opens: true, networks: [{ id: "lez-0.4", matches: true, accounts: Array(n).fill({}) }] }).text),
    ["Backup checked: it opens with your password and holds your LEZ 0.4 wallet, with its 4 accounts.", "Backup checked: it opens with your password and holds your LEZ 0.4 wallet, with its one account."]);
  check("backup: a choice only with two wallets, else which one", [has(true, true), has(false, true), has(true, false), has(false, false)].map(backupWhat),
    [{ choice: true, text: "" }, { choice: false, text: "Your LEZ 0.4 wallet." }, { choice: false, text: "Your LEZ 0.3 wallet." }, { choice: false, text: "There is no wallet here to back up yet." }]);
  check("backup: not read or unclear, no choice and none left out", [null, {}, has(undefined, true)].map((s) => [backupWhat(s).choice, backupNetworks("both", "lez-0.4", s)]), Array(3).fill([false, "lez-0.3,lez-0.4"]));
  check("Make a backup file closes a screen left open in Settings (Register a name), as the menu does", /function openBackup\(mode\) \{\n\s*go\("settings"\)\n(\s*\/\/.*\n)?\s*registering = false\n\s*gettingTokens = false\n\s*record = null\n\s*missing = ""\n/
    .test(readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8")), true);
  check("backup: one said to have no wallet is left out", backupNetworks("both", "lez-0.4", has(false, true)), "lez-0.4");
  const page = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml: which wallets there are is read again before a backup", /function makeBackup\(password\) \{[\s\S]{0,500}askLater\("backup_status"[\s\S]{0,400}makeBackupOf\(nets, password\)/.test(page), true);
  check("Main.qml: the backup's path never sets the page's width", /Layout\.fillWidth: false[^\n]*backupMade\.file/.test(page), false);
  check("folders line", backupFoldersLine([{ id: "lez-0.3", folder: "/Users/you/.lee/wallet" }, { id: "lez-0.4", folder: "/Users/you/.config/logos-names/lez-0.4/wallet" }]),
    "From /Users/you/.lee/wallet (LEZ 0.3) and /Users/you/.config/logos-names/lez-0.4/wallet (LEZ 0.4).");
  check("dialog path with spaces", dialogPath("file:///Users/you/Names%20Wallet%20Backups/b.lnsbackup"), "/Users/you/Names Wallet Backups/b.lnsbackup");
}

{
  const { compareLine, compareWords, compareDigitsDetail } = await import("./qml/logic.mjs");
  const words = { words: ["maple", "tiger", "seven", "lamp"], first: "b95db8", last: "6b299d" };
  check("words line", compareLine(words), "Check the page shows these four words. If they differ, stop.");
  check("words", compareWords(words), "maple · tiger · seven · lamp");
  check("digits under details", compareDigitsDetail(words), "Commitment starts b95db8 and ends 6b299d.");
  check("older bridge", [compareLine({ first: "b95db8", last: "6b299d" }), compareWords({ first: "b95db8" })], ["The page must show a commitment starting b95db8 and ending 6b299d.", ""]);
  // The bridge 5cad169's words (rfp-022 f2fbdd9 web/deposit/test/vectors/compare-words-v1.json): the
  // app shows what the module returns, as it returns it; it never makes words itself.
  const VECTORS = [[["cream", "laugh", "load", "visual"], "cream · laugh · load · visual"], [["valley", "venue", "pyramid", "notable"], "valley · venue · pyramid · notable"], [["expire", "mimic", "burst", "echo"], "expire · mimic · burst · echo"]];
  check("compare vectors: words_text shown as given", VECTORS.map(([words, text]) => compareWords({ words, words_text: text, first: "000000", last: "000000" })), VECTORS.map(([, text]) => text));
  check("compare vectors: the same from the words alone", VECTORS.map(([words]) => compareWords({ words })), VECTORS.map(([, text]) => text));
}

{
  const { WHATS_NEW } = await import("./qml/logic.mjs");
  check("what's new: three short lines", [WHATS_NEW.length, WHATS_NEW.every((l) => l.length > 0 && l.length <= 110)], [3, true]);
}

{
  const { bridgesToAdd, BRIDGE_V4_PROGRAM, receiveHoldLine, receiveCodeRefused, RECEIVE_DEPLOYMENT, BUNDLED_BRIDGE } = await import("./qml/logic.mjs");
  const V2 = "JECKBkvoc2e3dC18Wm6zZJEC2BGMwUwLsdZiQzYTnUx7", V3 = "4eaeK3yiqATXhpCEYEFMMtjUn1bS7HLxPwfrH31mXCvr";
  const { BRIDGE_V5_PROGRAM, BRIDGE_V6_PROGRAM, BRIDGE_V7_PROGRAM } = await import("./qml/logic.mjs");
  check("v4 to v7 added to a saved list without them", bridgesToAdd([V2, V3]), [V2, V3, BRIDGE_V4_PROGRAM, "CuV1ctZ2qJG4wQcXP4TBudVGKzNmdoYT3DpP1veHnDMA", "4PxaLAfPZDvpfZaR8SsC2Y7pYMPNwPPGVGMpjEVPQWed", "CdijfhGnf1NjyCvYTZcGijQZzZ6soNJQ75Piex1ZTM93"]);
  check("v6 and v7 added to the saved list of the last build", bridgesToAdd([V2, V3, BRIDGE_V4_PROGRAM, BRIDGE_V5_PROGRAM]), [V2, V3, BRIDGE_V4_PROGRAM, BRIDGE_V5_PROGRAM, BRIDGE_V6_PROGRAM, BRIDGE_V7_PROGRAM]);
  check("nothing to add", [bridgesToAdd([V2, V3, BRIDGE_V4_PROGRAM, BRIDGE_V5_PROGRAM, BRIDGE_V6_PROGRAM, BRIDGE_V7_PROGRAM]), bridgesToAdd([]), bridgesToAdd(null), bridgesToAdd(["a", "b", "c", "d", "e", "f"])], [null, null, null, null]);
  check("v2, then v3 make room when full; never past six", [bridgesToAdd([V2, V3, BRIDGE_V4_PROGRAM, "d", "e"]), bridgesToAdd([V2, V3, BRIDGE_V4_PROGRAM, BRIDGE_V5_PROGRAM, "e", "f"]), bridgesToAdd(["a", "b", "c", "d"])],
    [[BRIDGE_V6_PROGRAM, BRIDGE_V7_PROGRAM, BRIDGE_V4_PROGRAM, "d", "e", BRIDGE_V5_PROGRAM], [BRIDGE_V6_PROGRAM, BRIDGE_V7_PROGRAM, BRIDGE_V4_PROGRAM, BRIDGE_V5_PROGRAM, "e", "f"], ["a", "b", "c", "d", BRIDGE_V4_PROGRAM, BRIDGE_V5_PROGRAM]]);
  check("Receive's deployment is v5", RECEIVE_DEPLOYMENT, "bridge-test-network-v5");
  const now = { build: { commit: BUNDLED_BRIDGE[0].build }, deployment: { name: "bridge-test-network-v4", bridge_program: BRIDGE_V4_PROGRAM } };
  check("no hold with the shipped bridge read", receiveHoldLine(now, [V2, V3, BRIDGE_V4_PROGRAM]), "");
  check("hold with an older bridge", receiveHoldLine({ build: { commit: "5cad169x" }, deployment: now.deployment }, [V2, V3]).startsWith("New codes come from the new LEZ Bridge"), true);
  check("hold with a bridge the wallet doesn't read", receiveHoldLine(now, [V2, V3]).startsWith("This wallet doesn't read"), true);
  check("no config, no hold", receiveHoldLine(null, []), "");
  check("refused: an older build", receiveCodeRefused("The deposit code of dep-1 can't be shown again: it was made by an older build of this module, which did not keep the vault it was for. Nothing was guessed").line,
    "This code can't be shown again: an older LEZ Bridge made it and didn't keep what's needed.");
  check("refused: other reasons, the reason kept for Details", [receiveCodeRefused("there is no deposit dep-9 on this computer").line, receiveCodeRefused("x").detail], ["This code can't be shown again.", "x"]);
}

{
  const { receiveProgress, receiveWhere, receiveRowsShown, receiveSteps, codeOlderVault, claimErrorTitle, receivesFrom } = await import("./qml/logic.mjs");
  // The bridge 0acf483: a receive it can't follow, and one arrived where the relay moved on.
  const lost = receiveProgress({ stage: "unknown", action: "recover", text: "It was made by an older build…" });
  check("a receive the bridge can't follow", [lost.stage, lost.card, lost.detail, lost.claim], ["lost", "Can't be followed here", "It was made by an older build…", false]);
  check("unknown without recover is still checking", receiveProgress({ stage: "unknown" }).stage, "checking");
  const moved = receiveProgress({ stage: "claimable", relay: false, text: "Arrived: 0.1 ETH is ready to claim on bridge v3 (an older vault)." });
  check("arrived, the relay moved on: no Claim", [moved.stage, moved.claim, moved.tone], ["noclaim", false, "plain"]);
  check("arrived with the relay: Claim", receiveProgress({ stage: "claimable", relay: true }).claim, true);
  const v3 = { id: "bridge-test-network-v3", label: "bridge v3", current: false };
  check("where: only when not the current vault", [receiveWhere({ deployment: v3 }, null), receiveWhere(null, { deployment: v3 }), receiveWhere({ deployment: Object.assign({}, v3, { current: true }) }, null), receiveWhere(null, null)], ["bridge v3", "bridge v3", "", ""]);
  const shown = receiveRowsShown([{ id: "a", symbol: "ETH", amount: "0.1", account: "A", deployment: v3 }], { a: { stage: "deposited", final_in_min: 5 } }, {}, 0, true).rows[0];
  check("card row says the older vault", shown.where, "bridge v3");
  check("steps: lost sits on Deposit, noclaim on Claim", [receiveSteps({ stage: "lost" }).find((x) => x.state === "now").key, receiveSteps({ stage: "noclaim" }).find((x) => x.state === "now").key], ["deposit", "claim"]);
  check("older-vault code", [codeOlderVault({ deployment: "bridge-test-network-v3" }), codeOlderVault({ deployment: "bridge-test-network-v5" }), codeOlderVault({}), codeOlderVault(null), codeOlderVault({ deployment: v3 }), codeOlderVault({ deployment: "bridge-test-network-v4" })], [true, false, false, false, true, true]);
  check("relay_other_bridge title", claimErrorTitle("relay_other_bridge"), "The relay no longer pays claims on this vault");
  check("receivesFrom keeps the deployment", receivesFrom({ receives: [{ id: "a", deployment: v3 }] })[0].deployment.label, "bridge v3");
}

{
  // 15 Nov, the owner's first v4 claim: the programs step's Approve stayed dim (two accounts shared
  // with the bridge, none ticked, the choice hidden), then "Try again" looped on the cancelled job.
  const { preTicked, sheetChoices, claimJobFor, claimErrorLine, addNameNotYours } = await import("./qml/logic.mjs");
  const two = { kind: "programs", app: "lez_bridge", choices: [{ account: "Public/AAA", granted: true }, { account: "Public/BBB", granted: true }, { account: "Public/CCC" }] };
  check("programs: the claim's account is ticked", preTicked(two, false, "BBB"), ["Public/BBB"]);
  check("programs: the claim's account with its prefix too", preTicked(two, false, "Public/BBB"), ["Public/BBB"]);
  check("programs: no hint, two shared: none (the sheet then shows the choice)", preTicked(two, false, ""), []);
  check("programs: one shared, no hint", preTicked({ kind: "programs", choices: [{ account: "Public/AAA", granted: true }] }, false, ""), ["Public/AAA"]);
  check("programs: an app that may be a fake: none", preTicked(two, true, "BBB"), []);
  check("programs: only the claim's account is offered", sheetChoices(two, "BBB").map((c) => c.account), ["Public/BBB"]);
  check("programs: without a claim, every account", sheetChoices(two, "").length, 3);
  check("other kinds keep their choices", sheetChoices({ kind: "connect", choices: two.choices }, "BBB").length, 3);
  const callChoices = [{ account: "Public/AAA", granted: true }, { account: "Public/BBB" }, { account: "Public/CCC" }];
  check("call: only the accounts shared with the app are offered (Vest's claim, 21 Nov)", sheetChoices({ kind: "call", choices: callChoices }, "").map((c) => c.account), ["Public/AAA"]);
  check("relayed call: the same", sheetChoices({ kind: "relayed_call", choices: callChoices }, "").length, 1);
  check("call with nothing shared: every account (no dead end)", sheetChoices({ kind: "call", choices: [{ account: "Public/AAA" }, { account: "Public/BBB" }] }, "").length, 2);
  check("payments keep every account", sheetChoices({ kind: "transfer", choices: callChoices }, "").length, 3);
  const chk = { id: "rc-1", deposit: { account: "Public/BBB", leaf_index: 2 } };
  check("a cancelled job of this check is history", claimJobFor([{ id: "j1", check: "rc-1", state: "cancelled" }], chk), null);
  check("a failed one too", claimJobFor([{ id: "j1", check: "rc-1", state: "failed" }], chk), null);
  check("a running one is found", claimJobFor([{ id: "j2", check: "rc-1", state: "running" }, { id: "j1", check: "rc-1", state: "cancelled" }], chk).id, "j2");
  check("a done one is found", claimJobFor([{ id: "j3", check: "rc-1", state: "done" }], chk).id, "j3");
  check("wallet_rejected says which", [
    claimErrorLine("wallet_rejected", { message: "Nobody answered it in the Names app within 10 minutes; nothing was signed or sent." }),
    claimErrorLine("wallet_rejected", { message: "Cancelled; nothing was signed or sent." }),
    claimErrorLine("wallet_rejected", { message: "You rejected it in the Names app; nothing was signed or sent." }),
    claimErrorLine("wallet_rejected", {})],
    ["Nobody answered the approval within 10 minutes, so nothing was signed or sent.", "The approval was cancelled, so nothing was signed or sent.",
     "The approval was rejected, so nothing was signed or sent.", "The approval ended without a yes, so nothing was signed or sent."]);
  const { canApprove } = await import("./qml/logic.mjs");
  const progs = { kind: "programs", app: "lez_bridge", choices: two.choices, sheet: { warnings: ["no label"] } };
  check("programs: ticked box + the claim's account enables Approve", canApprove({ request: progs, chosen: preTicked(progs, false, "BBB"), risky: true, understood: true }), true);
  check("programs: the box not ticked: dim", canApprove({ request: progs, chosen: ["Public/BBB"], risky: true, understood: false }), false);
  check("programs: no account ticked: dim (the short sheet then shows the accounts)", canApprove({ request: progs, chosen: [], risky: true, understood: true }), false);
  check("relayed call: its account and a built sheet", canApprove({ request: { kind: "relayed_call", account: "Public/BBB", sheet: { warnings: [] } }, chosen: ["Public/BBB"], risky: false }), true);
  check("relayed call refused by the wallet: dim", canApprove({ request: { kind: "relayed_call", sheet: { refused: true } }, chosen: ["Public/BBB"] }), false);
  check("connect with the hint ticked", canApprove({ request: { kind: "connect", choices: two.choices }, chosen: preTicked({ kind: "connect", choices: two.choices, account_hint: "Public/BBB" }, false, ""), risky: false }), true);
  check("secret with its account", canApprove({ request: { kind: "secret", account: "Public/AAA", choices: [{ account: "Public/AAA" }] }, chosen: preTicked({ kind: "secret", account: "Public/AAA", choices: [{ account: "Public/AAA" }] }, false, ""), risky: false }), true);
  const { receiveBalanceLine } = await import("./qml/logic.mjs");
  const blocks = [{ account: "Public/3J29s1Wy62NYMRuTe6MWXQrpWkqUAkv9t6PqzHWF7CNA", assets: [{ symbol: "wETH", name: "Wrapped Sepolia ETH (demo) · bridge v2", amount: "0" }, { symbol: "wETH", name: "Wrapped Sepolia ETH (v4) · bridge v4", amount: "0.01" }] }];
  check("balance line: the bridge that holds it, not v2's 0", receiveBalanceLine(blocks, "Public/3J29s1Wy62NYMRuTe6MWXQrpWkqUAkv9t6PqzHWF7CNA", "ETH"), "3J29s1…7CNA now holds 0.01 wETH.");
  const { normalizedReply } = await import("./qml/logic.mjs");
  check("normalize through callModuleAsync (JSON-encoded once or twice)", [normalizedReply('"jef04"').value, normalizedReply(JSON.stringify(JSON.stringify("jef04"))).value, normalizedReply('""').value, normalizedReply("jef04").value, normalizedReply(JSON.stringify({ success: true, value: "jef04" })).value],
    ["jef04", "jef04", "", "jef04", "jef04"]);
  check("normalize: a real busy answer stays busy", normalizedReply(JSON.stringify({ success: false, busy: true, error: "busy" })).kind, "busy");
  check("Add: a name not yours", [addNameNotYours("Adding the name didn't finish: this wallet doesn't hold jef04, so it isn't added."), addNameNotYours("Adding the name didn't finish: Error: jef04 is not registered"), addNameNotYours("Adding the name didn't finish: couldn't reach the sequencer")], [true, true, false]);
}

// ── Send back to Ethereum ──
{
  const { sendBackOffer, sendBackAmounts, sendBackSymbol, sendBackCode, sendBackCodeTitle, sendBackProgress, sendBacksFrom, sendBackRowsShown, sendBackSteps, sendBackBurnHeld, clockShown, BRIDGE_V4_PROGRAM, bridgeNetRows } = await import("./qml/logic.mjs");
  const V3 = "4eaeK3yiqATXhpCEYEFMMtjUn1bS7HLxPwfrH31mXCvr";
  const weth = (bridge, base) => ({ symbol: "wETH", bridge, base, decimals: 18 });
  check("offered on v5 too", sendBackOffer(weth("CuV1ctZ2qJG4wQcXP4TBudVGKzNmdoYT3DpP1veHnDMA", "10000000000000000")), true);
  check("offered on v4 with a denomination held", [sendBackOffer(weth(BRIDGE_V4_PROGRAM, "10000000000000000")), sendBackOffer(weth(BRIDGE_V4_PROGRAM, "9999999999999999")), sendBackOffer(weth(V3, "100000000000000000")), sendBackOffer(null)], [true, false, false, false]);
  check("dUSDC on v4 from 100", [sendBackOffer({ symbol: "dUSDC", bridge: BRIDGE_V4_PROGRAM, base: "100000000" }), sendBackOffer({ symbol: "LEZ", bridge: BRIDGE_V4_PROGRAM, base: "999" })], [true, false]);
  check("amounts held only", sendBackAmounts(null, weth(BRIDGE_V4_PROGRAM, "150000000000000000")).map((d) => d.text + "@" + d.index), ["0.01@0", "0.1@1"]);
  check("amounts from the registry", sendBackAmounts({ tokens: [{ symbol: "ETH", denoms: [{ index: 0, value: "10000000000000000" }, { index: 1, value: "100000000000000000" }, { index: 2, value: "1000000000000000000" }] }] }, weth(BRIDGE_V4_PROGRAM, "1000000000000000000")).map((d) => d.text), ["0.01", "0.1", "1"]);
  check("a registry without values falls back", sendBackAmounts({ tokens: [{ symbol: "ETH", denoms: [] }] }, weth(BRIDGE_V4_PROGRAM, "10000000000000000")).map((d) => d.text), ["0.01"]);
  check("no amounts below the smallest", sendBackAmounts(null, weth(BRIDGE_V4_PROGRAM, "1")), []);
  check("symbol for the bridge", [sendBackSymbol("wETH"), sendBackSymbol("dUSDC"), sendBackSymbol("X")], ["ETH", "dUSDC", "X"]);
  const code = "logoswd1qyqqqqqqqqqzr7dm2wcgqnmxn3uq7c2yupx7qfguwl6zcw0d2ej8zhwpsa8x4a5xg9ws3xcqp";
  check("code from a link, spaces, capitals", [sendBackCode(code), sendBackCode("https://nameswallet.app/bridge/#" + code), sendBackCode("  " + code.slice(0, 20) + "\n" + code.slice(20) + " "), sendBackCode(code.toUpperCase()), sendBackCode("logosdep1abc"), sendBackCode("")], [code, code, code, code, "", ""]);
  check("code titles", ["other_vault", "other_chain", "bad_code:checksum", "x"].map(sendBackCodeTitle), ["This code is for another bridge vault", "This code is for another chain", "That is not a usable code", "The code was refused"]);
  const at = (s) => "T" + s;
  const stages = ["planned", "approve", "burning", "burned", "burn_unclear", "recorded", "proving", "proved", "wrapped", "releasable", "released", undefined];
  check("stage tones", stages.map((stage) => sendBackProgress(stage ? { stage } : null, 0, at).tone), ["ready", "ready", "wait", "wait", "problem", "ready", "wait", "wait", "wait", "ready", "done", "plain"]);
  check("stage actions", stages.map((stage) => sendBackProgress({ stage }, 0, at).action), ["burn", "", "", "", "check", "prove", "", "seal", "", "release", "", ""]);
  check("burned: the honest wait, no time promised", [sendBackProgress({ stage: "burned" }, 0, at).headline, sendBackProgress({ stage: "burned" }, 0, at).detail],
    ["Waiting for Ethereum to record it.", ""]);
  {
    // A v7 send-back (seq-sig gate): the LEZ Bridge's `text`/`wait` with `update` (rfp-022 V7-IN-WALLET.md §2, sendback.rs
    // gate_wait_text, word for word) are the waiting line; v4/v5 carry `text` but no `update`, and keep the generic wait.
    const window = { stage: "burned", update: { window_s: 600, pending: true, finalizable_at: 5000, block_id: 28000, covers: true, dead: false },
      text: "Burned. Waiting for the 10-minute contest window: Ethereum has the update that records this burn, and it can be applied when the window ends.",
      wait: { what: "the 10-minute contest window", until: 5000, seconds: 600 } };
    const w = sendBackProgress(window, 4400, at);
    check("v7 burned: the contest window is the wait", [w.stage, w.card, w.headline, w.tone, w.action, w.gate],
      ["burned", "Burned · waiting for the 10-minute contest window until T5000", "Waiting for the 10-minute contest window: Ethereum has the update that records this burn, and it can be applied when the window ends.", "wait", "", true]);
    const passed = { stage: "burned", update: { window_s: 600, pending: true, finalizable_at: 5000, block_id: 28000, covers: true, dead: false },
      text: "Burned. The contest window has passed: waiting for the update that records this burn to be applied on Ethereum.",
      wait: { what: "the update to be applied on Ethereum (its contest window has passed)", until: null, seconds: null } };
    const nothing = { stage: "burned", update: { window_s: 600, pending: false, dead: false },
      text: "Burned. Waiting for the next update on Ethereum: two of the bridge's signers sign its blocks, then a proof is made (by hand today, so hours).",
      wait: { what: "the next update on Ethereum (two of the bridge's signers sign, then a proof; by hand today)", until: null, seconds: null } };
    const dead = { stage: "burned", update: { window_s: 600, pending: false, dead: true },
      text: "Burned, but the bridge's update gate on Ethereum has stopped: it can't take updates any more. Nothing is lost on the bridge test network; ask the bridge's operator.",
      wait: { what: "an update the bridge's gate can no longer take (it has stopped)", until: null, seconds: null } };
    check("v7 burned: window passed, nothing staged, a stopped gate", [passed, nothing, dead].map((x) => { const p = sendBackProgress(x, 6000, at); return [p.card, p.headline, p.tone] }), [
      ["Burned · waiting for the update to be applied on Ethereum", "The contest window has passed: waiting for the update that records this burn to be applied on Ethereum.", "wait"],
      ["Burned · waiting for the next update on Ethereum", "Waiting for the next update on Ethereum: two of the bridge's signers sign its blocks, then a proof is made (by hand today, so hours).", "wait"],
      ["Burned · waiting for an update the bridge's gate can no longer take", "Burned, but the bridge's update gate on Ethereum has stopped: it can't take updates any more. Nothing is lost on the bridge test network; ask the bridge's operator.", "problem"]]);
    check("v7 burned: past the window's end no time is promised", sendBackProgress(window, 5000, at).card, "Burned · waiting for the 10-minute contest window");
    const v5 = sendBackProgress({ stage: "burned", text: "Burned. Waiting for Ethereum to record it: the bridge operator posts updates by hand today.", wait: { what: "the next update on Ethereum (the bridge operator, by hand today)", seconds: null }, update: null }, 0, at);
    check("v4/v5 burned: unchanged (no update, so the module's text is not used)", [v5.card, v5.headline, v5.gate], ["Burned · waiting for Ethereum to record it", "Waiting for Ethereum to record it.", undefined]);
    check("the card row carries the window too", sendBackRowsShown([{ id: "s7", amount: "0.01 ETH", account: "Public/A", recipient: "0xR", stage: "burned" }], { s7: window }, {}, 4400 * 1000)[0].progress.card,
      "Burned · waiting for the 10-minute contest window until T5000".replace("T5000", clockShown(5000)));
  }
  {
    // The hand steps are said once, in one place (SEND_BACK_BY_HAND), and the times come from one constant.
    const { SEND_BACK_TIMES, SEND_BACK_BY_HAND, sendBackByHand } = await import("./qml/logic.mjs");
    check("by hand: said for the stages that wait on it", ["burning", "burned", "recorded", "proving", "proved", "wrapped"].map(sendBackByHand), [false, true, false, false, true, false]);
    check("by hand: the one line names both hand steps", [/update/.test(SEND_BACK_BY_HAND), /wrapper/.test(SEND_BACK_BY_HAND)], [true, true]);
    check("no stage repeats the by-hand line", ["burned", "proved"].map((stage) => /by hand/.test(sendBackProgress({ stage }, 0, at).detail + sendBackProgress({ stage }, 0, at).headline)), [false, false]);
    check("times from one place", [sendBackProgress({ stage: "proving" }, 0, at).headline.includes(SEND_BACK_TIMES.proof), sendBackProgress({ stage: "proved" }, 0, at).headline.includes(SEND_BACK_TIMES.wrap), sendBackProgress({ stage: "burning" }, 0, at).headline.includes(SEND_BACK_TIMES.burn)], [true, true, true]);
    check("burn unclear: a problem with Check again, never 'look in the Names app'", (() => { const x = sendBackProgress({ stage: "burn_unclear", text: "Included in a block, but the account's balance did not go down: it may have been refused. Look in the Names app." }, 0, at); return [x.tone, x.action, /Names app/.test(x.detail)] })(), ["problem", "check", false]);
  }
  check("wrapped: releasable at the vault's time", [sendBackProgress({ stage: "wrapped", releasable_at: 5000 }, 4000, at).headline, sendBackProgress({ stage: "wrapped", releasable_at: 5000 }, 5000, at).headline], ["Releasable at T5000.", "Releasable any minute now."]);
  check("recorded: the earliest release under it", sendBackProgress({ stage: "recorded", releasable_at: 5000 }, 1000, at).detail, "Releasable at T5000 at the earliest (the vault's delay).");
  check("proof and wrapper times", [sendBackProgress({ stage: "proving" }, 0, at).headline, sendBackProgress({ stage: "proved" }, 0, at).headline], ["Making the release proof on this computer: about 20 s.", "Proof made. Next: its Ethereum wrapper (about 3 min once it is run), then the release."]);
  check("approved, the relay refused: its words, not a wait for approval", [sendBackProgress({ stage: "approve", note: "The bridge's relay refused the burn: cap. Nothing was sent." }, 0, at).headline, sendBackProgress({ stage: "approve", note: "x" }, 0, at).tone], ["Signed; the bridge's relay hasn't sent it yet and tries again at each check.", "wait"]);
  check("the endpoint busy is not a relay refusal", sendBackProgress({ stage: "approve", busy: true, note: "The bridge's endpoint is busy; trying again shortly." }, 0, at).headline, "Waiting for your approval.");
  const { rateLimited } = await import("./qml/logic.mjs");
  check("429 words are a wait", [rateLimited("HTTP 429 Too Many Requests"), rateLimited("can't reach the bridge test network: too many requests"), rateLimited("The bridge's endpoint is busy; trying again shortly."), rateLimited("no such receive")], [true, true, true, false]);
  check("clock is HH:MM", /^[0-2][0-9]:[0-5][0-9]$/.test(clockShown(1763208000)), true);
  check("send_backs rows", sendBacksFrom({ send_backs: [{ id: "sb-1", amount_text: "0.01 ETH", account: "Public/A", recipient: "0xAb", words_text: "a · b · c · d", stage: "burned", symbol: "ETH" }, { stage: "x" }] }),
    [{ id: "sb-1", amount: "0.01 ETH", account: "Public/A", recipient: "0xAb", words: "a · b · c · d", stage: "burned", symbol: "ETH", deployment: null }]);
  const rows = sendBackRowsShown([{ id: "a", stage: "burned" }, { id: "b", stage: "released" }, { id: "c", stage: "released" }], { a: { stage: "recorded" } }, { b: 1000 }, 2000);
  check("card rows: under way, and received only for a while", rows.map((x) => x.id + ":" + x.progress.stage), ["a:recorded", "b:released"]);
  const now = (st) => sendBackSteps(st).find((x) => x.state === "now");
  check("steps follow the stage", [now({ stage: "choose" }).key, now({ stage: "address" }).key, now({ stage: "needs", needs: "secret" }).key, now({ stage: "planned", extras: ["secret"] }).key, now({ stage: "approve" }).key, now({ stage: "burned" }).key, now({ stage: "wrapped" }).key],
    ["source", "address", "secret", "burn", "burn", "back", "back"]);
  check("steps: a first-time question stays in the row", sendBackSteps({ stage: "burned", extras: ["secret"] }).map((x) => x.short + ":" + x.state), ["Account:done", "Address:done", "Keys:done", "Approved:done", "Ethereum:now"]);
  check("steps: received, all done", sendBackSteps({ stage: "released" }).map((x) => x.state), ["done", "done", "done", "done"]);
  check("steps: the last title", sendBackSteps({ stage: "released" })[3].title, "Received on Ethereum");
  check("names_update said plainly", [sendBackBurnHeld({ needs: "names_update" }), sendBackBurnHeld({ stage: "approve" })], ["This Names Wallet can't sign a burn yet: it needs a newer Names build. Nothing was signed or sent.", ""]);
  const read = { bridges: [{}, {}], accounts: [{ account: "Public/A", found: true, native: "0", tokens: [{ symbol: "wETH", amount: "100000000000000000", decimals: 18, bridge: BRIDGE_V4_PROGRAM, bridge_label: "bridge v4", definition: "D" }] }] };
  const asset = bridgeNetRows(read, null)[0].assets[1];
  const { sendBackSources } = await import("./qml/logic.mjs");
  const blocks = [
    { account: "Public/A", assets: [{ symbol: "LEZ", amount: "5" }, { symbol: "wETH", amount: "0.1", bridge: BRIDGE_V4_PROGRAM, base: "100000000000000000" }] },
    { account: "Public/B", assets: [{ symbol: "wETH", amount: "0.1", bridge: V3, base: "100000000000000000" }] },
    { account: "Public/C", watched: true, assets: [{ symbol: "wETH", amount: "1", bridge: BRIDGE_V4_PROGRAM, base: "1000000000000000000" }] },
    { account: "Public/D", viewOnly: true, assets: [{ symbol: "wETH", amount: "1", bridge: BRIDGE_V4_PROGRAM, base: "1000000000000000000" }] },
    { account: "Public/E", assets: [{ symbol: "dUSDC", amount: "100", bridge: BRIDGE_V4_PROGRAM, base: "100000000" }, { symbol: "wETH", amount: "0.001", bridge: BRIDGE_V4_PROGRAM, base: "1000000000000000" }] },
  ];
  check("sources: own accounts with a v4 denomination, nothing else", sendBackSources(blocks).map((x) => x.key), ["Public/A|sym:wETH", "Public/E|sym:dUSDC"]);
  check("sources: none", [sendBackSources([]).length, sendBackSources(null).length], [0, 0]);
  check("step 1 asks for the account and the amount", sendBackSteps({ stage: "choose" })[0].title, "Choose the account and the amount");
  check("card asset rows carry what Send back needs", [asset.bridge === BRIDGE_V4_PROGRAM, asset.base, asset.decimals, sendBackOffer(asset)], [true, "100000000000000000", 18, true]);
}

// ── Checks on demand (15 Nov): when asked, once on view, by itself only for jobs and short waits ──
{
  const { receiveAutoMode, sendBackAutoMode, bridgeNextCheck, CHECK_JOB_MS, CHECK_GENTLE_MS } = await import("./qml/logic.mjs");
  const now = 1_000_000;
  check("receive modes", ["requested", "deposited", "final", "claimable", "claimed", undefined].map((stage) => receiveAutoMode(stage ? { stage } : null)), ["none", "gentle", "gentle", "none", "none", "none"]);
  check("send-back modes", ["planned", "approve", "burning", "burned", "recorded", "proving", "proved", "releasable", "released", "burn_unclear"].map((stage) => sendBackAutoMode({ stage }).mode),
    ["none", "job", "job", "none", "none", "job", "none", "none", "none", "none"]);
  check("send-back: a relay refusal is not polled, a busy endpoint gently", [sendBackAutoMode({ stage: "approve", note: "refused" }).mode, sendBackAutoMode({ stage: "burned", busy: true, note: "busy" }).mode], ["none", "gentle"]);
  check("send-back: releasable time known", sendBackAutoMode({ stage: "wrapped", releasable_at: 2000 }), { mode: "at", at: 2005000 });
  const gentle = { mode: "gentle", focused: true }, job = { mode: "job", focused: false }, none = { mode: "none", focused: true };
  check("no timer when nothing shows", [bridgeNextCheck({ now, visible: false, frontmost: true, screen: "receive", items: [gentle, job] })], [0]);
  check("not in front: only a job goes on", [bridgeNextCheck({ now, visible: true, frontmost: false, screen: "receive", items: [gentle] }), bridgeNextCheck({ now, visible: true, frontmost: false, screen: "card", items: [job] })], [0, now + CHECK_JOB_MS]);
  check("the card checks by itself only for a job", [bridgeNextCheck({ now, visible: true, frontmost: true, screen: "card", items: [gentle, none] }), bridgeNextCheck({ now, visible: true, frontmost: true, screen: "card", items: [gentle, job] })], [0, now + CHECK_JOB_MS]);
  check("a waiting screen: gently, its own item only", [bridgeNextCheck({ now, visible: true, frontmost: true, screen: "receive", items: [gentle] }), bridgeNextCheck({ now, visible: true, frontmost: true, screen: "receive", items: [{ mode: "gentle", focused: false }] })], [now + CHECK_GENTLE_MS, 0]);
  check("an operator wait: nothing by itself", bridgeNextCheck({ now, visible: true, frontmost: true, screen: "sendback", items: [none] }), 0);
  check("a known time: once when it passes", [bridgeNextCheck({ now, visible: true, frontmost: true, screen: "sendback", items: [{ mode: "at", at: now + 600000, focused: true }] }), bridgeNextCheck({ now, visible: true, frontmost: true, screen: "sendback", items: [{ mode: "at", at: now - 1, focused: true }] })], [now + 600000, 0]);
  check("a job in progress still advances, quickly", bridgeNextCheck({ now, visible: true, frontmost: true, screen: "sendback", items: [{ mode: "job", focused: true }, gentle] }), now + CHECK_JOB_MS);
  check("gentle is 2-3 min, a job 5 s", [CHECK_GENTLE_MS >= 120000 && CHECK_GENTLE_MS <= 180000, CHECK_JOB_MS], [true, 5000]);
  // Check now works in every state: the line always offers it (Main.qml shows the button unless a
  // check runs), and asking is never refused by a mode: every stage maps to a mode, none throws.
  const stages = ["planned", "approve", "burning", "burned", "burn_unclear", "recorded", "proving", "proved", "wrapped", "releasable", "released", "x", undefined];
  const { checkButton } = await import("./qml/logic.mjs");
  check("Check now: pressable when idle, Checking… at once when pressed or while a check runs", [checkButton(false, false), checkButton(false, true), checkButton(true, false)],
    [{ label: "Check now", enabled: true }, { label: "Checking…", enabled: false }, { label: "Checking…", enabled: false }]);
  check("every stage has a mode", stages.every((stage) => ["none", "job", "gentle", "at"].indexOf(sendBackAutoMode({ stage }).mode) >= 0), true);
}

{
  // The uniform status lines (qml/STYLE.md): four kinds, waits never red.
  const { noticeKind, isWaitMessage, toneKind, setupKind, claimNext, approveWhy, receiveMakeWhy, STATUS_KINDS, claimErrorLine } = await import("./qml/logic.mjs");
  check("four kinds", STATUS_KINDS, ["working", "waiting", "problem", "done"]);
  const busy = "The wallet is busy; still working.";
  const noAnswer = "No answer from the wallet yet: it may still be working on it. Look before trying again.";
  const starting = "Starting… the wallet is still loading (up to half a minute after Basecamp opens).";
  check("busy, no answer and starting are waits, not problems", [noticeKind(busy, true), noticeKind(noAnswer, true), noticeKind(starting, true)], ["waiting", "waiting", "waiting"]);
  check("a real failure is a problem", noticeKind("That is not a program ID.", true), "problem");
  // sayRead says the starting line with `false` (say(shown, shown !== moduleStarting)): still a wait.
  check("starting said with false is a wait, not a green tick", noticeKind(starting, false), "waiting");
  check("a plain note has no kind", noticeKind("That account has no name.", "plain"), "");
  check("a colour typed any way is saved as #rrggbb; anything else isn't one",
    ["ccff00", "#CCFF00", " #cf0 ", "", undefined, "red", "#12345", "ccff000"].map(Logic.colourTyped),
    ["#ccff00", "#ccff00", "#ccff00", "", "", null, null, null])
  check("a plain result is done; a said kind is kept; nothing is nothing", [noticeKind("Added Gold to your wallet.", false), noticeKind("Sending 5 LEZ…", "waiting"), noticeKind("Asking the wallet to sign.", "working"), noticeKind("", true)], ["done", "waiting", "working", ""]);
  check("the bridge module busy and the 429 are waits", [isWaitMessage("The LEZ Bridge module is still answering an earlier call."), isWaitMessage("HTTP 429 Too Many Requests"), isWaitMessage("the relay refused")], [true, true, false]);
  check("tones", ["wait", "done", "problem", "ready", "plain"].map(toneKind), ["waiting", "done", "problem", "", ""]);
  check("setup states", ["failed", "stuck", "busy", "done", "install", "unload"].map(setupKind), ["problem", "problem", "waiting", "done", "", ""]);
  // A refusal no retry can change never offers Check again (it was a dead loop on "already claimed").
  check("already claimed: the way out", claimNext("already_claimed", false, true), { kind: "problem", label: "Back to the wallet", action: "back" });
  check("not final: a wait with Check now (the same words as everywhere)", claimNext("not_final", false, true), { kind: "waiting", label: "Check now", action: "check" });
  check("failed claim from an arrived deposit: Try again, not Choose file", claimNext("relay_refused", true, false), { kind: "problem", label: "Try again", action: "retry" });
  check("a bad file: choose another", claimNext("bad_file", false, true).label, "Choose another file");
  // relay_cap is also the bridge's answer for fees above what the relay pays (relayed.rs:684).
  check("relay_cap doesn't promise it is today's limit", /today's limit/.test(claimErrorLine("relay_cap")), false);
  check("reverted says it was included", claimErrorLine("reverted").includes("included"), true);
  check("rejected doesn't say who said no", /You said no|in your wallet/.test(claimErrorLine("wallet_rejected", { message: "You rejected it in the Names app; nothing was signed or sent." })), false);
  // A disabled Approve always says why.
  const req = { kind: "relayed_call", sheet: { warnings: ["x"] } };
  check("approveWhy: the tick", approveWhy({ request: req, busy: false, chosen: ["Public/A"], risky: true, understood: false }), "Tick the box above to approve.");
  check("approveWhy: nothing when it can be approved", approveWhy({ request: req, busy: false, chosen: ["Public/A"], risky: true, understood: true }), "");
  check("approveWhy: no account", approveWhy({ request: { kind: "connect" }, busy: false, chosen: [] }), "Choose the account above.");
  check("approveWhy: registry check", approveWhy({ request: { kind: "call", checking: true }, chosen: ["a"] }), "Waiting for the Program Registry's answer.");
  check("receiveMakeWhy", [receiveMakeWhy({ account: "A", ticked: false }), receiveMakeWhy({ account: "", ticked: true }), receiveMakeWhy({ account: "A", ticked: true }), receiveMakeWhy({ asking: true })],
    ["Tick “Not private” above to make the code.", "Choose the account above.", "", ""]);
}

{
  // The page itself keeps to STYLE.md: red only in problem lines, no red boxes, no violet text, one
  // back button, an honest Reject.
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("no red borders (tick boxes, buttons)", (qml.match(/border\.color:[^\n]*root\.alarm/g) || []).length, 0);
  check("no red Hint: problems go through StatusLine", qml.split("\n").filter((l) => /\bHint \{[^\n]*root\.alarm/.test(l)).length, 0);
  check("no violet under-way text tone", /root\.underway\b/.test(qml), false);
  check("one back button: no tiny ‹ Wallet / ← Back links", [/"‹ Wallet"/.test(qml), /"← Back"/.test(qml)], [false, false]);
  // "Not now" only where nothing is refused: the settlement's consent (§4a), which leaves it as it was,
  // and a checked bridge code (Settings → Bridge, the owner's words: "Use this bridge / Not now"; nothing is kept).
  check("no button says Not now for a reject", qml.split("\n").filter((l) => /label: "Not now"/.test(l) && !/sbSettleAsking = false/.test(l) && !/bridgeAddOpen = false/.test(l)).length, 0);
  check("the global notice says its kind", (qml.match(/root\.noticeIsError \? root\.alarm/g) || []).length, 0);
  check("every sub-page has the shared header", (qml.match(/PageHeader \{ title:/g) || []).length >= 9, true);
  // "If they ignore it, we ignore it": no timer reads the card's balances; the setup poll runs only on view.
  check("no 30 s card balance timer", /id: bridgeNetPoll/.test(qml), false);
  check("the setup poll waits for its step to be on screen", /"stuck"\) && root\.bridgeSetupOnView/.test(qml), true);
}

{
  // "Not now" rejected for good and the app then said "You said no": one label (Reject), and the
  // after-state never says who said no (the module also rejects when access was taken back).
  const { approvalEndedLine, approvalEnded, claimNext } = await import("./qml/logic.mjs");
  check("ended lines", ["rejected", "expired", "cancelled"].map(approvalEndedLine), ["The approval was rejected, so nothing was signed or sent.", "Nobody answered the approval within 10 minutes, so nothing was signed or sent.", "The approval was cancelled, so nothing was signed or sent."]);
  check("none says who said no", ["rejected", "expired", "cancelled"].map(approvalEndedLine).some((l) => /you said|in your wallet/i.test(l)), false);
  check("they offer Start again", ["rejected", "expired", "cancelled"].map((x) => approvalEnded(approvalEndedLine(x))), [true, true, true]);
  check("a rejected claim: Start again", claimNext("wallet_rejected", true, false), { kind: "problem", label: "Start again", action: "retry" });
}

{
  const { sealInputProblem, sendBackProgress } = await import("./qml/logic.mjs");
  const seal = "0xe71e6620" + "ab".repeat(256);
  check("seal box: other codes said plainly", [sealInputProblem("logoswd1qyqq"), sealInputProblem("LOGOSREL1QQ"), sealInputProblem("https://nameswallet.app/bridge/#logosdep1abc")],
    ["That is the withdraw-to code, not the seal. The seal starts 0xe71e6620.", "That is the release code, not the seal. The seal starts 0xe71e6620.", "That is a deposit code, not the seal. The seal starts 0xe71e6620."]);
  check("seal box: hex checks", [sealInputProblem(seal), sealInputProblem(seal.slice(2)), sealInputProblem("hello"), sealInputProblem("0x1234"), sealInputProblem(seal.slice(0, 100))],
    ["", "", "That isn't a seal: the seal is hex and starts 0xe71e6620.", "That isn't this proof's seal: it starts 0xe71e6620.", "The seal looks cut short: it is 260 bytes (520 hex digits) from 0xe71e6620."]);
  const proved = sendBackProgress({ stage: "proved" }, 0, String);
  check("after the proof: never complete, the next wait", [proved.tone, /complete|done|received/i.test(proved.headline + proved.card), proved.headline.indexOf("Next") >= 0], ["wait", false, true]);
  const stages = ["planned", "approve", "burning", "burned", "recorded", "proving", "proved", "wrapped", "releasable"];
  check("only released is done", stages.every((stage) => sendBackProgress({ stage }, 0, String).tone !== "done" && !/complete|received/i.test(sendBackProgress({ stage }, 0, String).headline)), true);
}

{
  const { faucetReply, grouped } = await import("./qml/logic.mjs");
  check("faucet: got, in a block", faucetReply({ ok: true, amount: "10000000", block: "11222" }, grouped), { line: "Got 10,000,000 LEZ · block 11222.", kind: "done", retry: false });
  // The module asks the faucet on its own thread: until its answer is in it says pending, a working
  // line (never red), and the app asks it again for the answer.
  check("faucet: an ask under way is working, asked again", faucetReply({ ok: false, code: "pending", retry: true, reason: "Asking the faucet…" }), { line: "Asking the faucet…", kind: "working", retry: true, pending: true, already: false });
  check("faucet: each refusal in the faucet's own words; only the faucet says it is empty (0.26.10)", [
    ["rate_limited", "this account or connection already had test LEZ today; try again tomorrow"], ["rate_limited", "Too many requests just now. Try again in a minute."], ["refused", "the faucet is empty until its next refill"], ["faucet_empty", "The faucet is empty; we refill it."], ["refused", ""]]
    .map(([code, reason]) => { const r = faucetReply({ ok: false, code, reason }); return [r.line, r.kind] }),
    [["this account or connection already had test LEZ today; try again tomorrow", "waiting"], ["Too many requests just now. Try again in a minute.", "waiting"], ["the faucet is empty until its next refill", "problem"], ["The faucet is empty; we refill it.", "problem"], ["The faucet said no.", "problem"]]);
  check("faucet: refusals plainly, waits not red", [faucetReply({ ok: false, code: "already_today", reason: "Once a day per account." }).kind, faucetReply({ ok: false, code: "busy", retry: true }).retry, faucetReply({ ok: false, code: "bad_key" }).kind, faucetReply({ ok: false, code: "faucet_empty" }).line],
    ["waiting", true, "problem", "The faucet is empty for now."]);
}

{
  const { sendBackProgress, sendBackAutoMode, bridgeNextCheck } = await import("./qml/logic.mjs");
  // The bridge's settlement service (rfp-022 NAMES-SEND-BACK.md §4a).
  const offer = { available: true, consent_needed: true, consent_text: SETTLE_CONSENT };
  const rec = sendBackProgress({ stage: "recorded", settle_offer: offer }, 0, () => "12:00");
  check("settle: offered on recorded", [rec.action, rec.more, rec.headline], ["settle", "prove", "Recorded on Ethereum: finish it on Ethereum."]);
  const pf = sendBackProgress({ stage: "recorded", settle_offer: Object.assign({}, offer, { prove_first: true }) }, 0, () => "12:00");
  check("settle: prove_first on recorded keeps Make the proof", [pf.action, pf.more, pf.card], ["prove", "", "Recorded on Ethereum · make the proof"]);
  const pfp = sendBackProgress({ stage: "proved", settle_offer: Object.assign({}, offer, { prove_first: true }) }, 0, () => "12:00");
  check("settle: prove_first once proved offers Finish", [pfp.action, pfp.card], ["settle", "Proof made · finish it"]);
  check("settle: not offered: the by-hand path as before", sendBackProgress({ stage: "recorded", settle_offer: { available: false, reason: "The service is paused." } }, 0).action, "prove");
  check("settle: its reason in small text", settleNotOffered({ stage: "recorded", settle_offer: { available: false, reason: "The service is paused." } }), "The service is paused.");
  const run = (stage, extra) => sendBackProgress(Object.assign({ stage: "recorded", settle_id: "s1", settle: Object.assign({ stage }, extra || {}) }), 0, () => "12:34");
  check("settle: stage words", ["queued", "proving", "wrapping", "releasing"].map((x) => run(x).headline),
    ["Waiting its turn on the bridge's machine.", "Making the release proof (about 20 s).", "Wrapping the proof for Ethereum (about 4 min).", "Sending the release on Ethereum."]);
  check("settle: its own text wins", run("queued", { text: "Waiting for memory on the bridge's machine." }).headline, "Waiting for memory on the bridge's machine.");
  check("settle: the vault's delay with a time", run("releasable_at", { releasable_at: 1 }).headline, "Waiting for the vault's delay, until 12:34.");
  check("settle: running has no button and checks every 30 s", [run("proving").action, sendBackAutoMode({ stage: "recorded", settle_id: "s1", settle: { stage: "proving" } }).mode], ["", "settle"]);
  check("settle: card", run("wrapping").card, "Finishing on Ethereum · Wrapping the proof for Ethereum");
  const failed = sendBackProgress({ stage: "recorded", settle_id: "s1", settle: { stage: "failed", error: "The service lost it." }, settle_offer: offer }, 0);
  check("settle: failed: its error, the button again", [failed.action, failed.detail, failed.tone], ["settle", "The service lost it.", "problem"]);
  check("settle: released with its tx", [sendBackProgress({ stage: "released", released_tx: "0xabc" }, 0).headline, sendBackProgress({ stage: "released", released_tx: "0xabc" }, 0).detail], ["Released on Ethereum.", "Sepolia transaction 0xabc."]);
  check("settle: the next check in 30 s on its own screen in front", bridgeNextCheck({ visible: true, frontmost: true, screen: "sendback", now: 1000, items: [{ mode: "settle", focused: true }] }), 31000);
  check("settle: consent sentence verbatim", SETTLE_CONSENT, "This wallet has no proof helper, so the bridge's service will make the proof: it learns which burn pays which Ethereum address.");
}

{
  const { bridgeCodeInput, bridgeRowLine, bridgeActiveLine, bridgeCheckShown, bridgesWith, BRIDGE_CODE_WARNING, codeOlderVault, numbered,
          RECEIVE_DEPOSIT_STEPS, BRIDGE_V4_PROGRAM, BRIDGE_V5_PROGRAM } = await import("./qml/logic.mjs");
  // Settings → Bridge (rfp-022 NAMES-SEND-BACK.md §9): the code box, the list, the check's answer.
  check("bridge code: pasted with spaces, or in the page's link", [bridgeCodeInput(" logosbr1abc\n").code, bridgeCodeInput("https://nameswallet.app/bridge/#logosbr1xyz").code, bridgeCodeInput("LOGOSBR1ABC").code], ["logosbr1abc", "logosbr1xyz", "LOGOSBR1ABC"]);
  check("bridge code: another kind of code, or nothing", [bridgeCodeInput("logoswd1abc").problem, bridgeCodeInput("hello").problem, bridgeCodeInput("").problem, bridgeCodeInput("logosdep1q").code],
    ["That is another kind of code. A bridge code starts logosbr1.", "This is not a bridge code. A bridge code starts logosbr1.", "", ""]);
  check("bridge warning: one plain sentence", BRIDGE_CODE_WARNING, "A bridge code decides where your deposits go: take it only from the bridge's own page.");
  const v5 = { id: "bridge-test-network-v5", label: "bridge v5", kind: "built in", vault_short: "0xAFbD…eD10", current: true };
  const v6 = { id: "added-abc", label: "bridge v6", kind: "added", vault_short: "0x6666…6666", endpoint_host: "lez.example.org" };
  check("bridge rows", [bridgeRowLine(v5), bridgeRowLine(v6), bridgeRowLine(null)], ["bridge v5 · vault 0xAFbD…eD10 · built in", "bridge v6 · vault 0x6666…6666 · added · lez.example.org", ""]);
  check("the chosen bridge in a sentence", [bridgeActiveLine({ active_row: v5 }), bridgeActiveLine(null)], ["New receives and sends to Ethereum use bridge v5 (vault 0xAFbD…eD10, built in).", ""]);
  const checked = { ok: true, id: "added-abc", label: "bridge v6", vault_short: "0x6666…6666", endpoint_host: "lez.example.org", words_text: "a · b · c · d", checks: [{ ok: true, text: "The vault matches." }] };
  check("bridge check: a new bridge, checked", bridgeCheckShown(checked), { kind: "done", line: "Checked on Sepolia and on lez.example.org: bridge v6, vault 0x6666…6666.", words: "a · b · c · d", use: true, checks: ["✓ The vault matches."] });
  check("bridge check: built in, and already chosen", [bridgeCheckShown({ ok: true, builtin: true, label: "bridge v4", words_text: "w" }).line, bridgeCheckShown({ ok: true, builtin: true, current: true, label: "bridge v5" }).use],
    ["This is bridge v4, built into this app.", false]);
  check("bridge check: a mismatch is a problem, a network that can't be read a wait", [
    bridgeCheckShown({ ok: false, error: { code: "mismatch", message: "The deposit desk sends deposits elsewhere. Refused: nothing was added." }, checks: [{ ok: false, text: "desk" }] }),
    bridgeCheckShown({ ok: false, error: { code: "unreachable", message: "Sepolia can't be read now." } }).kind],
    [{ kind: "problem", line: "The deposit desk sends deposits elsewhere. Refused: nothing was added.", words: "", use: false, checks: ["✕ desk"] }, "waiting"]);
  // The wallet reads the chosen bridge: added to its list (at most 6), v2 and v3 make room first.
  const V2 = "JECKBkvoc2e3dC18Wm6zZJEC2BGMwUwLsdZiQzYTnUx7", V3 = "4eaeK3yiqATXhpCEYEFMMtjUn1bS7HLxPwfrH31mXCvr", V6 = "Six6", V7 = "Seven7", V8 = "Eight8", V9 = "Nine9";
  check("bridge list: added with room, unchanged when there", [bridgesWith([V3, BRIDGE_V4_PROGRAM, BRIDGE_V5_PROGRAM], V6, []), bridgesWith([V2, V3, BRIDGE_V4_PROGRAM, BRIDGE_V5_PROGRAM], BRIDGE_V5_PROGRAM, []), bridgesWith([V2, V3, BRIDGE_V4_PROGRAM, BRIDGE_V5_PROGRAM, V6], V7, [])],
    [[V3, BRIDGE_V4_PROGRAM, BRIDGE_V5_PROGRAM, V6], null, [V2, V3, BRIDGE_V4_PROGRAM, BRIDGE_V5_PROGRAM, V6, V7]]);
  check("bridge list: a seventh bridge takes v2's place, then v3's", [bridgesWith([V2, V3, BRIDGE_V4_PROGRAM, BRIDGE_V5_PROGRAM, V6, V7], V8, [BRIDGE_V5_PROGRAM]), bridgesWith([V8, V3, BRIDGE_V4_PROGRAM, BRIDGE_V5_PROGRAM, V6, V7], V9, [V8])],
    [[V8, V3, BRIDGE_V4_PROGRAM, BRIDGE_V5_PROGRAM, V6, V7], [V8, V9, BRIDGE_V4_PROGRAM, BRIDGE_V5_PROGRAM, V6, V7]]);
  check("bridge list: a bridge with deposits on it is kept; full when all are", [bridgesWith([V2, V3, BRIDGE_V4_PROGRAM, BRIDGE_V5_PROGRAM, V6, V7], V8, [V2, V3, BRIDGE_V5_PROGRAM, V6, V7]), bridgesWith(["a", "b", "c", "d", "e", "f"], V8, ["a", "b", "c", "d", "e", "f"])],
    [[V2, V3, V8, BRIDGE_V5_PROGRAM, V6, V7], "full"]);
  // v6 and v7 are added bridges to the LEZ Bridge ("added-" and their cfgId's first 6 bytes): named
  // by their program where a row has it, else by that id; any other added bridge keeps its own name.
  const { bridgeLabelOf, receiveWhere } = await import("./qml/logic.mjs");
  const v6row = { id: "added-7d1a304a12a4", label: "sepolia-v6", kind: "added", vault_short: "0x95cE…427E", bridge_program: "4PxaLAfPZDvpfZaR8SsC2Y7pYMPNwPPGVGMpjEVPQWed", endpoint_host: "lez.nameswallet.app" };
  const v7row = { id: "added-7ef9153b69a3", label: "", kind: "added", vault_short: "0x4D7B…d23E", bridge_program: "CdijfhGnf1NjyCvYTZcGijQZzZ6soNJQ75Piex1ZTM93" };
  check("v6 and v7 named on their rows", [bridgeRowLine(v6row), bridgeRowLine(v7row), bridgeActiveLine({ active_row: v7row })],
    ["bridge v6 · vault 0x95cE…427E · added · lez.nameswallet.app", "bridge v7 · vault 0x4D7B…d23E · added", "New receives and sends to Ethereum use bridge v7 (vault 0x4D7B…d23E, added)."]);
  check("v6 and v7 named by the bridge's id alone (a deployment view)", [bridgeLabelOf({ id: "added-7d1a304a12a4", label: "added-7d1a304a12a4" }), bridgeLabelOf({ id: "added-7ef9153b69a3", label: "added-7ef9153b69a3" }),
    receiveWhere({ deployment: { id: "added-7d1a304a12a4", label: "added-7d1a304a12a4", current: false } }), receiveWhere({ deployment: { id: "added-7ef9153b69a3", label: "added-7ef9153b69a3", current: true } })],
    ["bridge v6", "bridge v7", "bridge v6", ""]);
  check("another added bridge keeps its own name; built-ins by program", [bridgeLabelOf({ id: "added-0123456789ab", label: "my bridge" }), bridgeLabelOf({ id: "added-0123456789ab", label: "" }), bridgeLabelOf({ id: "x", bridge_program: BRIDGE_V4_PROGRAM, label: "y" }), bridgeLabelOf(null)],
    ["my bridge", "added-0123456789ab", "bridge v4", ""]);
  check("bridge check of the v7 code: named bridge v7", bridgeCheckShown({ ok: true, id: "added-7ef9153b69a3", label: "sepolia-v7", bridge_program: "CdijfhGnf1NjyCvYTZcGijQZzZ6soNJQ75Piex1ZTM93", vault_short: "0x4D7B…d23E", endpoint_host: "lez.nameswallet.app" }).line,
    "Checked on Sepolia and on lez.nameswallet.app: bridge v7, vault 0x4D7B…d23E.");
  // A code made on another bridge than the one chosen now is "for an older vault"; the bridge says which is current.
  check("older vault: the bridge's current flag wins", [codeOlderVault({ deployment: { id: "added-abc", current: true } }), codeOlderVault({ deployment: { id: "bridge-test-network-v5", current: false } })], [false, true]);
  // What to do next, numbered (owner, 2026-11-16).
  check("receive: the deposit step in order", numbered(RECEIVE_DEPOSIT_STEPS), [
    "1. Copy the link and open it in the browser with your Ethereum wallet.",
    "2. Check the page shows these four words. If they differ, stop.",
    "3. Deposit there, then come back here and press Check now."]);
}

{
  const { sendBackAddress, sendBackCode, addressHalves, sendBackCodeTitle } = await import("./qml/logic.mjs");
  // Bridge to Ethereum by a pasted address (owner, 2026-11-16): its case kept (the checksum lives in it).
  const A = "0x68B54942A37aE5ceBA34D47eFB8d33a293d3975d";
  check("address: kept as pasted, from a link, with spaces", [sendBackAddress(" " + A + "\n"), sendBackAddress("https://x/#" + A), sendBackAddress("0X" + A.slice(2))], [A, A, A]);
  check("address: not one", [sendBackAddress(A.slice(0, 41)), sendBackAddress("logoswd1abc"), sendBackAddress(""), sendBackCode(A)], ["", "", "", ""]);
  check("address: two halves to read back", addressHalves(A), ["0x68B54942A37aE5ceBA34", "D47eFB8d33a293d3975d"]);
  check("address: refusal title", sendBackCodeTitle("bad_address:no_checksum"), "That address can't be used");
  const { SEND_BACK_PRIVATE_HINT, historyLine } = await import("./qml/logic.mjs");
  // The receiving account's past: nothing sent and nothing held; sent from; holding; not read. Never "new".
  check("history: zero/zero, sent, holds, unknown", [historyLine({ checked: true, sent: 0, balance: "0" }), historyLine({ checked: true, sent: 3, balance: "0" }).text,
    historyLine({ checked: true, sent: 0, balance: "5000000000000000", balance_text: "0.005 ETH" }).text, historyLine({ checked: false }), historyLine(null).text],
    [{ kind: "", text: "Nothing has been sent from this account and it holds nothing." },
     "This account has been used before (3 transactions sent). Anyone can see its history. For privacy, add a new account in your wallet and use that one. Or carry on: it's your choice.",
     "This account has been used before (holds 0.005 ETH). Anyone can see its history. For privacy, add a new account in your wallet and use that one. Or carry on: it's your choice.",
     { kind: "unknown", text: "Couldn't check this account's history." }, ""]);
  check("history: one sent and holding a speck", historyLine({ checked: true, sent: 1, balance: "1" }).text.indexOf("(1 transaction sent / holds less than 0.0001 ETH)") > 0, true);
  const { ethAtMost4 } = await import("./qml/logic.mjs");
  check("history: at most 4 decimals", ["4885795182198553171", "5000000000000000", "1000000000000000000", "1234567000000000000000", "0", "99999999999999"].map(ethAtMost4), ["4.8857", "0.005", "1", "1,234.567", "0", "less than 0.0001"]);
  check("history: never says new or unused", [historyLine({ checked: true, sent: 0, balance: "0" }).text, historyLine({ checked: true, sent: 2, balance: "0" }).text].some((t) => /\b(unused)\b|^New account/i.test(t)), false);
  check("the privacy hint suggests, never requires", [SEND_BACK_PRIVATE_HINT.startsWith("Want it private?"), /must|need to|required/i.test(SEND_BACK_PRIVATE_HINT.split(":")[0])], [true, false]);
}

{
  const { sendBackOffer, sendBackSources, sendBackElsewhere, BRIDGE_V4_PROGRAM, BRIDGE_V5_PROGRAM } = await import("./qml/logic.mjs");
  // Send-backs are planned on the bridge chosen in Settings → Bridge: only its balances are offered
  // (an added bridge's too); the others are named with where to choose them.
  const weth = (bridge, base, label) => ({ symbol: "wETH", bridge, base, amount: "0.01", bridgeLabel: label || "" });
  const v5 = { program: BRIDGE_V5_PROGRAM, release: "proof" }, v6 = { program: "Six6", release: "proof" };
  check("chosen bridge: its balance only", [sendBackOffer(weth(BRIDGE_V5_PROGRAM, "10000000000000000"), v5), sendBackOffer(weth(BRIDGE_V4_PROGRAM, "10000000000000000"), v5), sendBackOffer(weth("Six6", "10000000000000000"), v6), sendBackOffer(weth("Six6", "10000000000000000"), { program: "Six6", release: "never" })], [true, false, true, false]);
  const blocks = [{ account: "Public/A", assets: [weth(BRIDGE_V5_PROGRAM, "10000000000000000", "bridge v5")] }];
  check("chosen bridge: the other bridge's balance is named", [sendBackSources(blocks, { program: BRIDGE_V4_PROGRAM, release: "proof" }).length, sendBackElsewhere(blocks, { program: BRIDGE_V4_PROGRAM, release: "proof" }), sendBackElsewhere(blocks, v5), sendBackElsewhere(blocks, null)],
    [0, "0.01 wETH on bridge v5: choose bridge v5 in Settings → Bridge to send it back.", "", ""]);
}

{
  // The private claim and the private send-back (rfp-022 proposal/PRIVATE-IN-WALLET-SCOPE.md, step 7).
  const L = await import("./qml/logic.mjs");
  const PRIV = "Private/yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z";
  // The adapter: every bridge call the private screens make, in one place.
  check("private adapter: the bridge's calls", L.PRIVATE_BRIDGE, { receive: "make_deposit_request", claimPlan: "claim_plan", claim: "claim", job: "job", jobs: "jobs",
    sendBackPlan: "send_back_plan", sendBackBurn: "send_back_burn", afterUncertain: "after_uncertain",
    // wallet-next (docs/WALLET-NEXT-MODULE-CONTRACT.md): the address step and the card's Remove.
    sendBackCheck: "send_back_check", sendBackRecipients: "send_back_recipients", addressBookList: "address_book_list", addressBookSave: "address_book_save",
    addressBookRemove: "address_book_remove", receiveRemove: "receive_remove", sendBackRemove: "send_back_remove" });
  check("private adapter: features (PRIVATE-IN-WALLET.md)", [L.privateCan(["private_claim_standin"], "claim"), L.privateCan(["private_claim_standin"], "receive"), L.privateCan(["receive"], "receive"), L.privateCan(null, "sendBack"),
    L.privateCan(["private_send_back"], "sendBack"), L.privateCan(["private_send_back"], "nothing")], [true, true, false, false, true, false]);
  check("private send-back as the module plans it", [L.sendBackIsPrivate({ kind: "private", account: "x" }), L.sendBackIsPrivate({ route: "private_call" })], [true, true]);
  check("private send-back: the burn's reply carries the job", L.privateReply({ id: "sb-1", stage: "approve", burn_phase: "approve", wallet_job: "wr-2", job: { id: "wr-2", state: "running", phase: "approve", request: "r2" } }).job.id, "wr-2");
  check("private refusal: the bridge's float is low (the operator tops it up): a wait", L.privateRefusal("float_low").kind, "waiting");
  // Replies: a first-time question (flat, and claim_plan's nested one), a job, a status carrying one, a refusal, an older Names.
  const job = { id: "wr-1", kind: "claim", subject: "dep-p1", request: "r1", state: "running", phase: "approve", wallet_request: { state: "pending", check: "ready" } };
  check("private reply: needs", [L.privateReply({ needs: "secret", request: { request: "r0" } }).kind, L.privateReply({ ok: false, needs: { needs: "connect", request: { request: "r0" } } }).needs.needs], ["needs", "connect"]);
  check("private reply: job", [L.privateReply(job).kind, L.privateReply({ stage: "approve", job: job }).kind, L.privateReply({ stage: "approve", job: job }).job.id], ["job", "status", "wr-1"]);
  check("private reply: refusal, older Names, plain", [L.privateReply({ ok: false, error: { code: "not_final", message: "x" } }).error.code, L.privateReply({ needs: "names_update" }).kind, L.privateReply({ ok: true }).kind, L.privateReply(null).kind],
    ["not_final", "held", "other", "other"]);
  check("private reply: a public send-back is not a job", L.privateReply({ id: "sb-1", stage: "planned" }).kind, "status");
  check("private job found again", [L.privateJobFor({ jobs: [Object.assign({}, job, { state: "done", id: "wr-0" }), job] }, ["claim"], "dep-p1").id, L.privateJobFor({ jobs: [job] }, ["claim"], "dep-2"), L.privateJobFor([job], [], "dep-p1").id],
    ["wr-1", null, "wr-1"]);
  // The job as the screens say it.
  const st = (j) => L.privateJob(Object.assign({}, job, j), "claim");
  check("private job: checking, then the sheet", [st({ wallet_request: { state: "pending", check: "checking" } }).stage, st({}).stage, st({}).tone], ["checking", "approve", "ready"]);
  check("private job: proving (simulated again first), sending", [st({ phase: "simulate", wallet_request: { state: "approved" } }).stage, st({ phase: "simulate", wallet_request: { state: "approved" } }).detail,
    st({ phase: "prove" }).headline, st({ phase: "submit" }).stage, st({ phase: "confirm" }).tone],
    ["proving", "Your wallet checks it once more, then proves it.", "Proving the claim on this computer: about 10 minutes.", "sending", "wait"]);
  check("private job: done", [st({ state: "done", phase: "done", result: { tx: "ab", ok: true } }).headline, st({ state: "done", result: { tx: "ab" } }).tx, L.privateJob(Object.assign({}, job, { state: "done" }), "burn").card],
    ["Claimed privately.", "ab", "Burned privately"]);
  check("private job: the wallet's check stopped it", [st({ state: "failed", error: { code: "wallet_check", message: "The Names Wallet's check stopped this call. Open the Names app to see why." } }).headline, st({ state: "failed", error: { code: "wallet_check" } }).tone],
    ["Your wallet couldn't check this claim, so it can't be approved. Nothing was signed or sent.", "problem"]);
  check("private job: failed while proving, in the wallet's words (no 'open the Names app' inside it)", st({ state: "failed", phase: "prove", error: { code: "wallet_failed", message: "The Names Wallet says: proving stopped: out of memory. Open the Names app for the details." } }).headline,
    "Your wallet couldn't finish the claim: proving stopped: out of memory.");
  check("private job: failed while sending says it may be proved", st({ state: "failed", phase: "submit", error: { code: "wallet_failed", message: "The Names Wallet says: refused." } }).detail, "It may have been proved but not sent.");
  check("private job: ended (never says who said no)", [st({ state: "cancelled", wallet_request: { state: "rejected", check: "ready" } }).headline, st({ state: "cancelled", wallet_request: { state: "expired", check: "ready" } }).headline,
    st({ state: "cancelled", wallet_request: { state: "expired", check: "checking" } }).headline, st({ state: "cancelled", wallet_request: { state: "cancelled" } }).stage],
    ["The approval was rejected, so nothing was signed or sent.", "Nobody answered the approval within 10 minutes, so nothing was signed or sent.",
     "Your wallet's check took more than 10 minutes, so the request lapsed before it could be approved. Nothing was signed or sent.", "ended"]);
  check("private job: a lapse while still checking is not 'nobody answered'", /Nobody answered/.test(st({ state: "cancelled", wallet_request: { state: "expired", check: "checking" } }).headline), false);
  check("private job: only the busy note shows", [L.privateNoteShown("Asking your Names Wallet how this stands: busy. Asking again shortly."), L.privateNoteShown("Your wallet is proving it on this computer (about 11 minutes, about 9.5 GB of memory).")],
    ["Asking your Names Wallet how this stands: busy. Asking again shortly.", ""]);
  check("private job: none", [L.privateJob(null, "claim"), L.privateJob(undefined, "burn")], [null, null]);
  // The wait's clock.
  check("private clock", [L.privateElapsed(1000, 1000 + 252000), L.privateElapsed(0, 5), L.privateElapsed(1000, 1000 + 5000)],
    ["4:12 so far · about 10 minutes in all.", "Proving takes about 10 minutes.", "0:05 so far · about 10 minutes in all."]);
  check("private clock: past 15 min it says so, and that it goes on", L.privateElapsed(1, 1 + 17 * 60000), "17:00 so far · about 10 minutes in all. It is taking longer than usual; it goes on.");
  // The screen's stage and steps.
  check("private claim stage", [L.privateClaimStage({ looking: true }), L.privateClaimStage({}), L.privateClaimStage({ checking: true }), L.privateClaimStage({ asking: true }), L.privateClaimStage({ needs: true }),
    L.privateClaimStage({ uncertain: true }), L.privateClaimStage({ refused: true }), L.privateClaimStage({ job: { stage: "proving" }, checking: true })],
    ["looking", "start", "checking", "asking", "needs", "uncertain", "refused", "proving"]);
  const steps = (s) => L.privateClaimSteps(s).map((x) => (x.state === "done" ? "✓" : x.state === "now" ? ">" : "") + x.short);
  check("private claim steps", [steps({ stage: "start" }), steps({ stage: "needs", needs: "secret" }), steps({ stage: "proving", extras: ["secret"] }), steps({ stage: "sending" }), steps({ stage: "done" }), steps({ stage: "failed", failedAt: "prove" })],
    [["✓Arrived", ">Approve", "Prove", "Claim"], ["✓Arrived", ">Keys", "Approve", "Prove", "Claim"], ["✓Arrived", "✓Keys", "✓Approved", ">Prove", "Claim"], ["✓Arrived", "✓Approved", "✓Proved", ">Claim"],
     ["✓Arrived", "✓Approved", "✓Proved", "✓Claimed"], ["✓Arrived", "✓Approved", ">Prove", "Claim"]]);
  check("private claim steps: the last says claimed only when done", [L.privateClaimSteps({ stage: "done" }).pop().title, L.privateClaimSteps({ stage: "proving" }).pop().title], ["Claimed privately", "Claim"]);
  check("private refusals: one action, waits amber", [L.privateRefusal("not_final"), L.privateRefusal("root_not_attested").kind, L.privateRefusal("already_claimed"), L.privateRefusal("wrong_account").label],
    [{ kind: "waiting", label: "Check now", action: "check" }, "waiting", { kind: "problem", label: "Back to the wallet", action: "back" }, "Back to the wallet"]);
  // Accounts and rows.
  const accts = [{ account: "Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk", kind: "public" }, { account: PRIV, kind: "private" }, { account: PRIV, kind: "private" }, { account: "Private/short", kind: "private" }];
  check("private accounts: private only, once, well formed", L.privateAccounts(accts), [PRIV]);
  check("private receive rows", [L.receiveIsPrivate({ account: PRIV }), L.receiveIsPrivate({ account: "yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z", account_kind: "private" }), L.receiveIsPrivate({ account: "Public/x" }), L.receiveIsPrivate(null),
    L.receiveAccountShown({ account: "yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z", account_kind: "private" })], [true, true, false, false, PRIV]);
  check("card rows keep the account's kind", L.receiveRowsShown([{ id: "d", symbol: "ETH", amount: "0.1", account: PRIV, account_kind: "private" }], { d: { stage: "claimable" } }, {}, 0, false).rows[0].account_kind, "private");
  // Make the deposit code: private needs a bridge that makes private codes, never the "Not private" tick.
  check("make why: private", [L.receiveMakeWhy({ kind: "private", able: true, account: PRIV, ticked: false }), L.receiveMakeWhy({ kind: "private", able: false, account: PRIV }), L.receiveMakeWhy({ kind: "private", able: true, account: "" })],
    ["", "This LEZ Bridge can't make private codes yet. Update it, or choose Public.", "Choose the account above."]);
  check("make why: public unchanged", [L.receiveMakeWhy({ account: "A", ticked: false }), L.receiveMakeWhy({ kind: "public", account: "A", ticked: true })], ["Tick “Not private” above to make the code.", ""]);
  // Send back from a private account: its holding when the wallet lists one, else every amount.
  const held = [{ token_program: "T", holdings: [{ account: PRIV, account_kind: "private", symbol: "wETH", balance: "100000000000000000", decimals: 18 }] }];
  const srcs = L.privateSendBackSources(accts, held);
  check("private sources: the holding", [srcs.length, srcs[0].account, srcs[0].amount, srcs[0].private], [1, PRIV, "0.1", true]);
  check("private sources: unknown balance offers every amount", [L.privateSendBackSources(accts, []).map((s) => s.asset.anyAmount), L.sendBackAmounts(null, L.privateSendBackSources(accts, [])[0].asset).map((d) => d.text)],
    [[true], ["0.01", "0.1", "1"]]);
  check("private sources: a holding caps the amounts", L.sendBackAmounts(null, srcs[0].asset).map((d) => d.text), ["0.01", "0.1"]);
  check("private send-back", [L.sendBackIsPrivate({ account: PRIV }), L.sendBackIsPrivate({ account: "Public/x" })], [true, false]);
  check("private send-back steps", L.sendBackSteps({ stage: "proving_burn", private: true }).map((x) => (x.state === "now" ? ">" : x.state === "done" ? "✓" : "") + x.short), ["✓Account", "✓Address", "✓Approved", ">Prove", "Ethereum"]);
  check("public send-back steps unchanged", L.sendBackSteps({ stage: "approve" }).map((x) => x.key), ["source", "address", "burn", "back"]);
  // No background polling: a private wait is read every 30 s, on its own screen, in front only.
  check("private pace", [L.PRIVATE_CHECK_MS >= 30000, L.sendBackAutoMode({ account: PRIV, stage: "approve" }).mode, L.sendBackAutoMode({ account: "Public/x", stage: "approve" }).mode, L.sendBackAutoMode({ account: PRIV, stage: "burned" }).mode],
    [true, "private", "job", "none"]);
  check("private pace: when", [L.bridgeNextCheck({ visible: true, frontmost: true, screen: "sendback", now: 1000, items: [{ mode: "private", focused: true }] }),
    L.bridgeNextCheck({ visible: true, frontmost: false, screen: "sendback", now: 1000, items: [{ mode: "private", focused: true }] }),
    L.bridgeNextCheck({ visible: true, frontmost: true, screen: "card", now: 1000, items: [{ mode: "private", focused: false }] })], [31000, 0, 0]);
  // Words: never "official", never "lookup"; one time for the proof.
  const words = [L.PRIVATE_RECEIVE_NOTE, L.PRIVATE_CLAIM_NOTE, L.PRIVATE_SEND_BACK_NOTE, L.PRIVATE_LEAVE_LINE]
    .concat(["approve", "simulate", "prove", "submit", "done"].map((p) => st({ phase: p }).headline))
    .concat(["claim", "burn"].map((w) => L.privateJob(Object.assign({}, job, { state: "failed", error: { code: "wallet_check" } }), w).headline + L.privateJob(Object.assign({}, job, { state: "failed", error: { code: "wallet_check" } }), w).detail));
  check("private words: no 'official', no 'lookup'", words.filter((w) => /official|look ?up/i.test(w)), []);
  check("private words: the time said once, as about 10 minutes", [L.PRIVATE_PROOF_TIME, [L.PRIVATE_RECEIVE_NOTE, L.PRIVATE_CLAIM_NOTE, L.PRIVATE_SEND_BACK_NOTE].every((w) => w.indexOf(L.PRIVATE_PROOF_TIME) >= 0)], ["about 10 minutes", true]);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  // Every string the page shows: never "official", never "lookup" (say "checking a name").
  const literals = qml.match(/"(?:[^"\\\n]|\\.)*"/g) || [];
  // (WALLET-ROADMAP item 4: the older "look up" strings now say "checking a name" too.)
  check("Main.qml strings: no 'official', no 'look up' in any form", literals.filter((l) => /official|look(s|ed|ing)?[ -]?up/i.test(l)), []);
  // The private wait's timers: one read every 30 s while its screen is open and in front; the 1 s clock reads nothing.
  check("private timer: 30 s, gated on its screen", /interval: Logic\.PRIVATE_CHECK_MS\s*\n\s*repeat: true\s*\n\s*running: root\.privateWaitOnView\s*\n\s*onTriggered: root\.privatePoll\(\)/.test(qml), true);
  check("private clock: moves the time only", /interval: 1000\s*\n\s*repeat: true\s*\n\s*running: root\.privateWaitOnView\s*\n\s*onTriggered: root\.privateNow = Date\.now\(\)\s*\n/.test(qml), true);
  check("private wait: only on its own screen, in front", /readonly property bool privateWaitOnView: section === "wallet" && receiveFrontmost/.test(qml), true);
  check("private screen: the wallet's own sheet in place", [/ApproveBody \{ visible: root\.appInline && root\.walletView === "pclaim"; inline: true \}/.test(qml), /readonly property bool appInline: appPrivateHere \|\|/.test(qml)], [true, true]);
  check("private screen: the bridge's calls only through the adapter", (qml.match(/bridgeCall\("(claim|claim_plan|job|jobs|make_deposit_request)"/g) || []).length, 0);
  check("private screen: every button says what it does at once", [/"Checking…" : pclaimScreen\.stage === "asking" \? "Asking your wallet…"/.test(qml), /root\.receiveAsking \? "Making the code…"/.test(qml)], [true, true]);
}

// ── wallet-next (rfp-022 proposal/WALLET-ROADMAP.md items 1, 4, 5, 7, 8): the address step of
//    Bridge to Ethereum, the saved addresses, Remove on the card, the "checking a name" wording. ──
{
  const L = await import("./qml/logic.mjs");
  const A = "0x68B54942A37aE5ceBA34D47eFB8d33a293d3975d";
  const B = "0xE2C4857976b346F8F9b3a7be714Cd92d0bF68680";
  const CODE = "logoswd1qyqqqqqqqqqzr7dm2wcgqnmxn3uq7c2yupx7qfguwl6zcw0d2ej8zhwpsa8x4a5xg9ws3xcqp";
  const ok = (key) => ({ ok: true, key, recipient: A, words_text: "lens · mushroom · enjoy · orient" });
  const st = (o) => L.addressStep(Object.assign({ canAddress: true }, o));
  // The box: empty at first; nothing pre-filled; the form says what it holds.
  check("address step: empty box", [st({ input: "" }).form, st({ input: "   " }).form, st({ input: "" }).show, st({ input: "" }).canContinue], ["empty", "empty", false, false]);
  check("address step: empty says what to do", st({ input: "" }).why, "Paste a code or an address, or choose a previous address.");
  check("address step: not a code or an address", [st({ input: "hello" }).form, st({ input: A.slice(0, 30) }).form, st({ input: "hello" }).show], ["bad", "bad", false]);
  check("address step: an address on a bridge that takes only codes", [st({ input: A, canAddress: false }).form, /Update it/.test(st({ input: A, canAddress: false }).why), st({ input: CODE, canAddress: false }).form], ["bad", true, "checking"]);
  check("address step: well-formed and not checked yet: check it now", [st({ input: A }).form, st({ input: A }).checkNow, st({ input: A, checking: true }).checkNow, st({ input: " " + CODE + "\n" }).key], ["checking", true, false, CODE]);
  check("address step: the words show only once checked", [st({ input: A, check: ok(A) }).show, st({ input: A, checking: true }).show, st({ input: A, error: "x", errorKey: A }).show], [true, false, false]);
  // The check belongs to the box's value: another value in the box hides it.
  check("address step: a check for another value is not shown", [st({ input: B, check: ok(A) }).show, st({ input: B, check: ok(A) }).form, st({ input: B, check: ok(A) }).checkNow], [false, "checking", true]);
  check("address step: a check without its key is not shown", st({ input: A, check: { ok: true, recipient: A } }).show, false);
  check("address step: refused, for this value only", [st({ input: A, error: "This address is all in small letters.", errorKey: A }).form, st({ input: A, error: "x", errorKey: B }).form], ["refused", "checking"]);
  // The tick is required; the button says why it waits.
  check("address step: continue only with the tick", [st({ input: A, check: ok(A) }).canContinue, st({ input: A, check: ok(A), ticked: true }).canContinue], [false, true]);
  check("address step: the reason under the disabled button", [st({ input: A, check: ok(A) }).why, st({ input: A, check: ok(A), ticked: true }).why], ["Tick “This is my address” to continue.", ""]);
  check("address step: not twice while the plan runs", st({ input: A, check: ok(A), ticked: true, asking: true }).canContinue, false);
  check("address step: the words of the design", [L.ADDRESS_CONTINUE, L.ADDRESS_TICK, L.ADDRESS_LAST_CHECK, L.ADDRESS_CHOOSE_TITLE, L.ADDRESS_SAVE_TITLE],
    ["I've checked the address — continue", "This is my address", "Last check before the burn. Withdrawals to a wrong address can't be recovered.", "Choose a previous address", "Save to my addresses"]);
  check("address step: the words line says what and where (roadmap 7: where to compare)", L.ADDRESS_WORDS_LINE, "These four words are a fingerprint of this address. Compare them on the bridge page: open nameswallet.app/bridge (Bridge to Ethereum) in your browser with that Ethereum wallet connected; it shows the same four words.");
  check("address step: the next step is named for what it does (roadmap 7)", L.ADDRESS_BURN_NEXT.indexOf("Next: approve the burn") === 0, true);
  check("address step: step 3 says the burn is next", /^Next: approve the burn /.test(L.ADDRESS_BURN_NEXT), true);
  check("address step: box key", [L.addressBoxKey(" " + A + " "), L.addressBoxKey("https://nameswallet.app/bridge/#" + CODE), L.addressBoxKey("nope")], [A, CODE, ""]);

  // The previous addresses: the book's names and words; an older bridge's recipients; each once.
  const book = { addresses: [{ address: A, short: "0x68B5…975d", nickname: "main", words_text: "lens · mushroom · enjoy · orient", last_used: 2, saved: true },
                             { address: B, short: "0xE2C4…8680", nickname: "", words_text: "maple · tiger · seven · lamp", last_used: 1, saved: false },
                             { address: A.toLowerCase(), nickname: "dup" }, { address: "0x123", nickname: "bad" }] };
  const rows = L.addressBookRows(book);
  check("previous addresses: each once, valid only, in order", rows.map((r) => r.address), [A, B]);
  check("previous addresses: name, short address and four words", [rows[0].title, rows[0].sub, rows[1].title, rows[1].sub],
    ["main", "0x68B5…975d · lens · mushroom · enjoy · orient", "Sent to before", "0xE2C4…8680 · maple · tiger · seven · lamp"]);
  const old = L.addressBookRows({ recipients: [{ account: "Public/x", address: A, short: "0x68B5…975d", last_used: 1 }] });
  check("previous addresses: an older bridge's list (no name, no words)", [old.length, old[0].title, old[0].sub, old[0].saved], [1, "Sent to before", "0x68B5…975d", false]);
  check("previous addresses: nothing", [L.addressBookRows(null), L.addressBookRows({}), L.addressBookRows({ addresses: "x" })], [[], [], []]);
  check("previous addresses: the one in the box", [L.addressBookChosen(rows, A).nickname, L.addressBookChosen(rows, A.toLowerCase()), L.addressBookChosen(rows, CODE), L.addressBookChosen(rows, " " + B).title], ["main", null, null, "Sent to before"]);

  // Save to my addresses: a short name, offered after the first send to an address without one.
  check("nickname rules", ["main", " ledger ", "", "x".repeat(25), "my wallet.2_b-c", "ünï", "a/b"].map(L.nicknameProblem),
    ["", "", "Give it a short name, such as main or ledger.", "Keep the name to 24 characters or fewer.", "", "Use letters, digits, spaces, dots, dashes or underscores.", "Use letters, digits, spaces, dots, dashes or underscores."]);
  const offer = (o) => L.addressSaveOffered(Object.assign({ can: true, stage: "burned", recipient: B, rows }, o));
  check("save offer: after the burn went out, unnamed address", [offer({}), offer({ stage: "released" }), offer({ stage: "settling" }), offer({ stage: "recorded" })], [true, true, true, true]);
  check("save offer: not before the burn, not a named one, not without the bridge's book", [offer({ stage: "planned" }), offer({ stage: "approve" }), offer({ recipient: A }), offer({ can: false }), offer({ recipient: "" })],
    [false, false, false, false, false]);
  check("save reply: saved", L.addressSaveReply({ ok: true, entry: { address: B, nickname: "ledger" }, addresses: book.addresses }, "ledger"),
    { ok: true, line: "Saved as “ledger”. The name stays in this wallet on this computer, never on chain.", kind: "done", rows });
  check("save reply: refused, in plain words", [L.addressSaveReply({ ok: false, error: { code: "full" } }, "x").line, L.addressSaveReply({ ok: false, error: { code: "bad_nickname" } }, "").line,
    L.addressSaveReply({ ok: false, error: { code: "x", message: "Kept as it was." } }, "a").line, L.addressSaveReply(null, "a").kind,
    L.addressSaveReply({ ok: false, error: { code: "nickname_taken" } }, "main").line, L.addressSaveReply({ ok: false, error: { code: "bad_address:no_checksum" } }, "main").line],
    ["Your list of addresses is full (50). Remove one in Settings → Bridge first.", "Give it a short name, such as main or ledger.", "Kept as it was.", "problem",
     "Another address already has that name. Choose another.", "That address can't be saved."]);

  // Remove on the card: offered only where removing can't lose money.
  const rp = (stage) => L.receiveProgress({ stage });
  check("remove: a receive with no deposit seen, or claimed", ["requested", "claimed"].map((x) => L.removeOffered("receive", rp(x))), [true, true]);
  check("remove: never a deposited, unclaimed receive", ["deposited", "final", "claimable", "unknown", undefined].map((x) => L.removeOffered("receive", rp(x))), [false, false, false, false, false]);
  check("remove: never a claimable receive whose relay moved on", L.removeOffered("receive", L.receiveProgress({ stage: "claimable", relay: false })), false);
  const sp = (stage, more) => L.sendBackProgress(Object.assign({ stage }, more || {}), 0);
  check("remove: a send-back never proposed, or released", [L.removeOffered("send_back", sp("planned"), { stage: "planned" }), L.removeOffered("send_back", sp("released"), { stage: "released" })], [true, true]);
  check("remove: never a send-back with a burn on its way", ["approve", "burning", "burned", "recorded", "proving", "proved", "wrapped", "releasable", "burn_unclear"].map((x) => L.removeOffered("send_back", sp(x), { stage: x })),
    [false, false, false, false, false, false, false, false, false]);
  check("remove: never while settling", L.removeOffered("send_back", sp("recorded", { settle_id: "s1", settle: { stage: "wrapping" } }), { stage: "recorded", settle_id: "s1", settle: { stage: "wrapping" } }), false);
  check("remove: a planned send-back with a burn sent or a wallet job", [L.removeOffered("send_back", sp("planned"), { stage: "planned", burn_tx: "ab" }),
    L.removeOffered("send_back", sp("planned"), { stage: "planned", wallet_job: "wr-1" }),
    L.removeOffered("send_back", sp("planned"), { stage: "planned", wallet_job: "wr-1" }, { id: "wr-1", state: "running" }),
    L.removeOffered("send_back", sp("planned"), { stage: "planned", wallet_job: "wr-1" }, { id: "wr-1", state: "cancelled" })], [false, false, false, true]);
  check("remove reply: the bridge's checks in words", [L.removeReply({ removed: true, code: "no_deposit" }, "receive"), L.removeReply({ removed: false, code: "deposited" }, "receive"),
    L.removeReply({ removed: false, code: "unreachable" }, "receive"), L.removeReply({ removed: false, code: "unreachable" }, "send_back").line],
    [{ removed: true, line: "No deposit was made for this code. Removed.", kind: "done" }, { removed: false, line: "A deposit was made for this code and isn't claimed yet, so it stays.", kind: "" },
     { removed: false, line: "Couldn't read Sepolia just now, so nothing was removed. Try again in a moment.", kind: "waiting" },
     "Couldn't read the LEZ testnet just now, so nothing was removed. Try again in a moment."]);
  check("remove reply: send-back words; the bridge's own text wins; gone already counts", [L.removeReply({ removed: true, code: "never_burned" }, "send_back").line, L.removeReply({ removed: false, code: "with_wallet" }, "send_back").line,
    L.removeReply({ removed: true, code: "released", text: "Released in tx 0xab. Removed." }, "send_back").line, L.removeReply({ removed: false, code: "not_found" }, "receive").removed, L.removeReply(null, "receive").kind],
    ["Nothing was burned for this send-back. Removed.", "The burn is waiting in your wallet. Reject it there first; this send-back stays.", "Released in tx 0xab. Removed.", true, "problem"]);
  check("remove: features name it", [L.bridgeNextCan(["receive_remove"], "receiveRemove"), L.bridgeNextCan(["send_back_remove"], "sendBackRemove"), L.bridgeNextCan(["address_book"], "addressBook"), L.bridgeNextCan(["send_back"], "addressBook"), L.bridgeNextCan(null, "receiveRemove")],
    [true, true, true, false, false]);

  // The words: "LNS names", never "official", never "look up" (WALLET-ROADMAP item 4).
  const words = [L.ADDRESS_BOX_HINT, L.ADDRESS_GET_CODE, L.ADDRESS_CHOOSE_TITLE, L.ADDRESS_WORDS_LINE, L.ADDRESS_TICK, L.ADDRESS_LAST_CHECK, L.ADDRESS_CONTINUE, L.ADDRESS_BURN_NEXT, L.ADDRESS_SAVE_TITLE, L.ADDRESS_SAVE_NOTE]
    .concat(["no_deposit", "claimed", "deposited", "never_burned", "released", "in_flight", "with_wallet", "unknown", "unreachable"].map((c) => L.removeReply({ code: c }, "receive").line));
  check("wallet-next words: no 'official', no 'look up'", words.filter((w) => /official|look(s|ed|ing)?[ -]?up/i.test(w)), []);

  // Main.qml: the address step and Remove as built.
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("wallet-next: the bridge's new calls only through the adapter", (qml.match(/bridgeCall\("(address_book_list|address_book_save|address_book_remove|receive_remove|send_back_remove|send_back_check|send_back_plan)"/g) || []).length, 0);
  // 44 Timers in Main.qml at 0520887: none added (the box is checked once per change, never repeated).
  // +1 on names-nft: Collectibles' read, only while that page is open and in front, every 30 s (nft.test.mjs).
  // +1 on wallet-1121: deedRetry, one-shot, restarted only while the module answers a name NFT read as busy.
  // +1 on names-return: returnTimer, one-shot, started only after the person answers another app's request.
  // +1 on names-fix2: followTimer, one-shot, only while an answer's outcome is being read.
  // +2 on names-vesting-menu: Vesting's read every 60 s only while that page is in view, and the
  // menu count's every 5 min only while Names is in front (vesting.test.mjs).
  // +2 on wallet-019: the move to the LEZ testnet's job check (3 s, only while its one job runs) and
  // status read (30 s, only while a moved name is still waiting).
  // +1 on 0.19.9: ChunkTech upload progress (2 s, only while a store_file request runs).
  // +2 on 0.19.18: Names Messages (the Turn on job check, 2 s while it runs; the unread badge, 15 s, off Messages).
  // +1 on 0.20.1: appActiveTimer (4 s, only while an approved private_call or "sent" call is still running/confirming).
  // +2 on 0.21.2 (Add a token): the accounts' slots read again (1.5 s, one-shot, only until the read
  // is in) and the set-up or funding followed (4 s, only while one of those requests is open).
  // 0.21.6 adds two: the registrations are read every 20 s while one is under way or looked for,
  // and a Copy link says "Copied" for a moment.
  // 0.23 (names-decouple) removes 3: Vesting's 2 timers and chunkProgressTimer.
  // 0.21.18 adds one: the quiet balance tick (every 10 s, a local ask; the module reads at most one
  // public account per tick, spaced).
  // 0.23.8 adds one: afterSendRereadTimer (one-shot burst at 5 s, 15 s, 40 s after a token send ends).
  // 0.23.9 adds one: followedSend timer (every 10 s while a send outlives the tool's wait, until settled).
  // 0.24.0 adds one: lezIntentPoll (every 3 s while an app's Basecamp intent is open; answers it by 9 minutes).
  // Names Remote adds one: Settings, Your phone (every 2 s while a phone is being connected, else 10 s; only on Settings).
  // Names Remote review adds one: appSettleTimer (one-shot, 1 s, when the request sheet shows another request).
  // 0.26.1 adds one: the conversation scrolls along while a selection is dragged past its edge (30 ms, only then).
  // 0.26.4 adds one: profileWait (one-shot, 30 s, while a Profile asked for is being read).
  // 0.26.15 adds one: how far the wallet's catch-up is (every 4 s while it goes on or nothing is read yet, else 30 s).
  check("wallet-next: no new timer", (qml.match(/^\s*Timer \{/gm) || []).length, 67);
  check("address step: the box is always shown, nothing pre-filled", [/Field \{ id: sbCodeField; Layout\.fillWidth: true; size: 15; code: true;/.test(qml), /Send to " \+ root\.sbSaved/.test(qml), /\(used before\)/.test(qml)], [true, false, false]);
  check("address step: the button is the tick's", /Action \{ label: root\.sbAsking \? "Getting it ready…" : Logic\.ADDRESS_CONTINUE; strong: true; enabledNow: sbAddressStep\.a\.canContinue; onPressed: root\.sbContinue\(\) \}/.test(qml), true);
  check("address step: the plan refuses an unticked or other value, and says so", /if \(!sbTicked \|\| sbCheck\.key !== Logic\.addressBoxKey\(sbCodeInput\)\) \{\s*\n\s*sbError = /.test(qml), true);
  check("address step: the box's hint follows what the bridge reads", [L.ADDRESS_BOX_HINT.indexOf("Ethereum address") > 0, L.ADDRESS_BOX_HINT_CODE.indexOf("address") < 0], [true, true]);
  check("remove: says Checking… at once", (qml.match(/text: busyHere \? "Checking…" : "Remove"/g) || []).length, 2);
  check("save: says Saving… at once", /label: root\.sbSaving \? "Saving…" : "Save"/.test(qml), true);
  check("wording: checked on LEZ 0.4", [/prefix: "LNS names and profiles: checked on"/.test(qml), /hint: "Check a name, such as jef"/.test(qml)], [true, true]);
}

{
  // The setup card names Basecamp's button as Basecamp labels it: "Unload" (Module Inspector),
  // never "Unload All" (2026-11-18).
  const L = await import("./qml/logic.mjs");
  const me = { name: "names_ui", installDir: "/x/plugins/names_ui" };
  const newMod = { name: "lez_bridge", hashes: { root: L.BUNDLED_BRIDGE[0].root } };
  const lines = [
    L.bridgeSetupState({ list: [me, newMod], bundle: "ok", answers: true, features: [], install: { phase: "unload" } }).line,
    L.bridgeSetupState({ list: [me, newMod], bundle: "ok", answers: false, stuck: true }).line,
    L.bridgeSetupState({ list: [me, newMod], bundle: "ok", answers: true, features: [] }).line,
  ];
  // Basecamp 0.4.1: Names can no longer read the installed packages (package_manager is closed to apps), so it cannot
  // tell that a newer bridge is already installed; the third case now points at App Manager instead of Unload.
  check("unload step: Basecamp's button is Unload", lines.map((line) => [/LEZ Bridge → Unload\. /.test(line), /Unload All/.test(line)]), [[true, false], [true, false], [false, false]]);
  check("0.4.1: a bridge update points at App Manager", /App Manager/.test(lines[2]), true);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("unload: no 'Unload All' anywhere the app shows", /Unload All/.test(qml), false);
}

{
  // a. Receive from Ethereum and Bridge to Ethereum start on the SMALLEST amount; the last one is
  // never remembered (2026-11-18).
  const L = await import("./qml/logic.mjs");
  const eth = L.receiveTokens({ tokens: [{ symbol: "ETH", denoms: [{ index: 0, text: "1", value: "1000000000000000000" }, { index: 1, text: "0.1", value: "100000000000000000" }, { index: 2, text: "0.01", value: "10000000000000000" }] }] })[0].denoms;
  check("smallest denomination by value (registry order not sorted)", L.smallestDenom(eth), 2);
  check("smallest denomination by text (no values: the fallback list)", L.smallestDenom([{ index: 0, text: "1,000" }, { index: 1, text: "100" }, { index: 2, text: "10,000" }]), 1);
  check("smallest: empty list", [L.smallestDenom([]), L.smallestDenom(null)], [-1, -1]);
  check("receive: nothing pressed: the smallest; pressed: kept; pressed on another token's list: the smallest",
    [L.denomOrSmallest(eth, -1), L.denomOrSmallest(eth, 0), L.denomOrSmallest([{ index: 0, text: "100" }, { index: 1, text: "1,000" }], 2)], [2, 0, 0]);
  check("Bridge to Ethereum: the smallest amount the account holds", L.smallestDenom(L.sendBackAmounts(null, { symbol: "wETH", base: "1010000000000000000" })),
    L.sendBackAmounts(null, { symbol: "wETH", base: "1010000000000000000" }).sort((a, b) => (BigInt(a.value) < BigInt(b.value) ? -1 : 1))[0].index);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("receive: the screen starts with no amount pressed (so the smallest)", [/property int receiveDenom: -1/.test(qml), (qml.match(/receiveDenom = -1/g) || []).length >= 3, /String\(receiveDenom\)/.test(qml)], [true, true, false]);
  check("send back: no amount kept from before (sbPick and the screen pick the smallest)", [(qml.match(/sbDenom = Logic\.smallestDenom\(sbAmounts\)/g) || []).length, /sbDenom = sbAmounts\[0\]\.index/.test(qml)], [2, false]);

  // b. A claimed receive's line reads the balance on the row's OWN bridge: a v5 claim said "now
  // holds 0.01 wETH" from v6's row while the account held 1.01 on v5 (2026-11-18).
  const acct = "Public/3J29s1Wy62NYMRuTe6MWXQrpWkqUAkv9t6PqzHWF7CNA";
  const two = [{ account: acct, assets: [
    { symbol: "LEZ", name: "Native", amount: "5" },
    { symbol: "wETH", name: "Wrapped Sepolia ETH · bridge v6", bridgeLabel: "bridge v6", amount: "0.01" },
    { symbol: "wETH", name: "Wrapped Sepolia ETH · bridge v5", bridgeLabel: "bridge v5", amount: "1.01" }] }];
  check("balance line: the v5 row reads v5, not v6", L.receiveBalanceLine(two, acct, "ETH", { id: "bridge-test-network-v5", label: "bridge v5", current: true }), "3J29s1…7CNA now holds 1.01 wETH.");
  check("balance line: the v6 row reads v6", L.receiveBalanceLine(two, acct, "ETH", { id: "added-1", label: "sepolia-v6" }), "3J29s1…7CNA now holds 0.01 wETH.");
  check("balance line: a bridge added from its code (\"added-…\", no version): never another bridge's balance", L.receiveBalanceLine(two, acct, "ETH", { id: "added-95cea20e4a1b", label: "added-95cea20e4a1b" }), "The balance of 3J29s1…7CNA shows on the Wallet card once the network is read again.");
  check("balance line: a bridge the card has no row for: no other bridge's balance", L.receiveBalanceLine(two, acct, "ETH", { id: "bridge-test-network-v4", label: "bridge v4" }), "The balance of 3J29s1…7CNA shows on the Wallet card once the network is read again.");
  check("balance line: one unlabelled row (one bridge): it", L.receiveBalanceLine([{ account: acct, assets: [{ symbol: "wETH", name: "Wrapped Sepolia ETH", amount: "0.2" }] }], acct, "ETH", { id: "bridge-test-network-v5", label: "bridge v5" }), "3J29s1…7CNA now holds 0.2 wETH.");
  check("balance line: a label as before", L.receiveBalanceLine(two, acct, "ETH", "bridge v5"), "3J29s1…7CNA now holds 1.01 wETH.");
  check("bridge key", [L.receiveBridgeKey({ id: "bridge-test-network-v5", label: "bridge v5" }), L.receiveBridgeKey({ id: "bridge-test-network", label: "bridge v2" }), L.receiveBridgeKey(null), L.receiveBridgeKey("bridge v12")], ["v5", "v2", "", "v12"]);
  check("card rows keep their deployment", L.receiveRowsShown([{ id: "r1", symbol: "ETH", amount: "1", account: acct, deployment: { id: "bridge-test-network-v5", label: "bridge v5" } }], {}, {}, 0, true).rows[0].deployment, { id: "bridge-test-network-v5", label: "bridge v5" });
  check("every balance line on screen passes the row's deployment, the read's time and the claim's", (qml.match(/Logic\.receiveBalanceLine\(/g) || []).length, (qml.match(/Logic\.receiveBalanceLine\([^)]*\.deployment, root\.bridgeNetReadAt, root\.receiveClaimedAt\[[^\]]+\.id\]\)/g) || []).length);
  // names-stall-3 review (4): "now holds" only from a read made after the claim.
  const one = [{ account: acct, assets: [{ symbol: "wETH", name: "Wrapped Sepolia ETH", amount: "0" }] }];
  check("balance line: a read from before the claim says nothing of what it holds now", L.receiveBalanceLine(one, acct, "ETH", { id: "bridge-test-network-v5", label: "bridge v5" }, 1000, 1001000 + 1), "The balance of 3J29s1…7CNA shows on the Wallet card once the network is read again.");
  check("balance line: a read after the claim does", L.receiveBalanceLine(one, acct, "ETH", { id: "bridge-test-network-v5", label: "bridge v5" }, 1002, 1001000), "3J29s1…7CNA now holds 0 wETH.");
  check("balance line: no read yet, a claim seen: nothing said", L.receiveBalanceLine(one, acct, "ETH", null, 0, 5000), "The balance of 3J29s1…7CNA shows on the Wallet card once the network is read again.");
  check("bridge read before a recent claim: asked again", [L.bridgeReadBeforeClaims(1000, { r: 1001000 }, 1002000, 120000), L.bridgeReadBeforeClaims(1002, { r: 1001000 }, 1002000, 120000), L.bridgeReadBeforeClaims(1000, { r: 1001000 }, 1001000 + 200000, 120000), L.bridgeReadBeforeClaims(0, {}, 5, 120000)], [true, false, false, false]);
  check("the claim's branch asks the bridge network afresh", /loadBridgeNet\(first\)/.test(qml) && /fresh: true/.test(qml), true);
  // names-stall-3 review (5): Bridge to Ethereum submits the amount it shows.
  // Merge wallet-1119: the registry rows carry eth_token, as the real registry() does; names-erc20 finds a token by address.
  const regA = { tokens: [{ symbol: "ETH", eth_token: "0x0000000000000000000000000000000000000000", denoms: [{ index: 0, value: "10000000000000000" }, { index: 1, value: "100000000000000000" }] }] };
  const regB = { tokens: [{ symbol: "ETH", eth_token: "0x0000000000000000000000000000000000000000", denoms: [{ index: 0, value: "50000000000000000" }, { index: 1, value: "10000000000000000" }] }] };
  const weth = { symbol: "wETH", base: "1000000000000000000" };
  const shownA = L.sendBackAmounts(regA, weth).filter(function(d) { return d.index === L.smallestDenom(L.sendBackAmounts(regA, weth)) })[0];
  check("send back: the index sent is the shown amount's on the bridge as read now", [L.sendBackIndexFor(regA, weth, shownA.value), L.sendBackIndexFor(regB, weth, shownA.value), L.sendBackIndexFor(regB, weth, "70000000000000000"), L.sendBackIndexFor(null, weth, shownA.value)], [0, 1, -1, -1]);
  check("send back: shown == submitted for every amount offered on either bridge", [regA, regB].every(function(reg) { return L.sendBackAmounts(reg, weth).every(function(d) { return L.sendBackAmounts(reg, weth).filter(function(x) { return x.index === L.sendBackIndexFor(reg, weth, d.value) })[0].value === d.value }) }), true);
  // Merge wallet-1119: the fresh check finds an ERC-20 the way its amounts were found (by address), not by a fixed symbol.
  const usdtAddr = "0x" + "11".repeat(20);
  const regU = { tokens: [{ symbol: "USDT", eth_token: usdtAddr, decimals: 6, denoms: [{ index: 0, value: "1000000000" }, { index: 1, value: "100000000" }] }] };
  const usdt = { symbol: "USDT", base: "5000000000", ethToken: usdtAddr, definition: "UsdtDef" };
  const tabU = L.bridgeTokens(regU, null);
  check("send back: an ERC-20's index on the bridge as read now, and shown == submitted for it", [L.sendBackIndexFor(regU, usdt, "100000000", tabU), L.sendBackIndexFor(regU, usdt, "7", tabU),
    L.sendBackAmounts(regU, usdt, tabU).every(function(d) { return L.sendBackIndexFor(regU, usdt, d.value, tabU) === d.index })], [1, -1, true]);
  check("send back: sbPlan sends the fresh registry's index, never the held one", [/sendBackIndexFor\(fresh, sbAsset, shown\.value, bridgeTokenTable\)/.test(qml), /sendBackPlan, \[Logic\.sendBackSymbol\(sbAsset\.symbol\), String\(sbDenom\)/.test(qml)], [true, false]);
  check("send back: a bridge change drops the held amounts; a new send-back reads them again", [/function bridgeChosen\(row\) \{\s*\/\/[^\n]*\n\s*receiveRegistry = null/.test(qml), /if \(sbFocus === "" && receiveRegistry === null\)/.test(qml)], [true, false]);
  // names-stall-3 review (6): Change shows whenever there is anything else to choose.
  check("send back: Change with one amount but a private account too", [L.sendBackChangeShown([{}], [{}], [{}]), L.sendBackChangeShown([{}], [{}], []), L.sendBackChangeShown([{}, {}], [{}], []), L.sendBackChangeShown([], [{}, {}], [])], [true, false, true, true]);
  check("send back: the Change link uses it, and the amount isn't picked again after Change", [/Link \{ visible: Logic\.sendBackChangeShown\(root\.sbAmounts, root\.sbSources, root\.sbPrivateSources\)/.test(qml), /!sbChangePressed\)\s*\n\s*sbDenom = Logic\.smallestDenom\(sbAmounts\)/.test(qml)], [true, true]);

  // c. Bridge to Ethereum step 1: the private-account note only while no public account is chosen.
  const priv = [{ account: "Private/AAA" }];
  check("private note: nothing chosen / a private account chosen / a public account chosen / no private accounts",
    [L.sendBackPrivateNoteShown(priv, "", false), L.sendBackPrivateNoteShown(priv, "Private/AAA", true), L.sendBackPrivateNoteShown(priv, "Public/BBB", false), L.sendBackPrivateNoteShown([], "", false)],
    [true, true, false, false]);
  check("private note: the screen uses the rule", /visible: Logic\.sendBackPrivateNoteShown\(root\.sbPrivateSources, root\.sbAccount, root\.sbFromPrivate\); color: root\.ink; text: Logic\.PRIVATE_SEND_BACK_NOTE/.test(qml), true);
}

// Roadmap 12: moving wrapped tokens between accounts on the bridge test network.
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("move units: 1.2 wETH, 0.01, .5, the smallest unit", [L.unitsText("1.2", 18), L.unitsText("0.01", 18), L.unitsText(".5", 18), L.unitsText("0.000000000000000001", 18)],
    ["1200000000000000000", "10000000000000000", "500000000000000000", "1"]);
  check("move units: not amounts", [L.unitsText("", 18), L.unitsText("0", 18), L.unitsText(".", 18), L.unitsText("1,5", 18), L.unitsText("1e3", 18), L.unitsText("0.0000000000000000001", 18), L.unitsText("-1", 18)],
    [null, null, null, null, null, null, null]);
  check("move units: past what a JS number holds, exactly", L.unitsText("123456789.123456789123456789", 18), "123456789123456789123456789");
  check("move amount problems", [L.moveAmountProblem("", 18, "1", "wETH"), L.moveAmountProblem("0.05", 18, "100000000000000000", "wETH"), L.moveAmountProblem("0.1", 18, "100000000000000000", "wETH"),
    L.moveAmountProblem("0.2", 18, "100000000000000000", "wETH"), L.moveAmountProblem("0", 18, "1", "wETH"), L.moveAmountProblem("-1", 18, "1", "wETH"),
    L.moveAmountProblem("1,5", 18, "1", "wETH"), L.moveAmountProblem("0.0000000000000000001", 18, "1", "wETH")],
    ["", "", "", "That's more than this account holds: 0.1 wETH.", "Enter an amount above 0.", "-1 is negative. Enter an amount above 0.",
     "1,5 isn't an amount. Use digits and one point, such as 0.01.", "0.0000000000000000001 has more than 18 digits after the point, the smallest unit of wETH."]);
  const own = [{ account: "Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk" }, "Public/7wx3U7qMRWopjKXH67t9WpuNiNyB12pXUhB6CNA1LznR", "Private/yGrP", "Public/9vXeAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"];
  const targets = L.moveTargets(own, "Public/9vXeAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", ["Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk"]);
  check("move targets: own public accounts but the one they leave, phrase ones first, imported marked",
    targets.map(function(t) { return [t.account.substr(7, 4), t.imported] }), [["7wx3", false], ["CCVd", true]]);
  check("imported accounts from backup_status", L.importedAccounts({ networks: [{ id: "lez-0.3", accounts: [{ account: "Public/A", imported: true }] }, { id: "lez-0.4", accounts: [{ account: "Public/B", imported: true }, { account: "Public/C", imported: false }] }] }, "lez-0.4"), ["Public/B"]);
  check("move to problems", [L.moveToProblem("", "Public/A"), L.moveToProblem("Private/X", "Public/A"), L.moveToProblem("Public/A", "Public/A"), L.moveToProblem("A", "Public/A"), L.moveToProblem("Public/nope!", "Public/B"), L.moveToProblem("alice", "Public/B")],
    ["", "Moving wrapped tokens to a private account isn't in the wallet yet: choose a public account.", "That's the account the tokens leave from. Choose another one.", "That's the account the tokens leave from. Choose another one.", "That isn't an account ID: it's Public/ and then letters and digits.", ""]);
  const plan = { amount_shown: "0.05", symbol: "wETH", bridge_label: "bridge v5", fee_payer: "Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk", to: "Public/7wx3U7qMRWopjKXH67t9WpuNiNyB12pXUhB6CNA1LznR", to_name: null };
  check("move fee line: checking, priced, held", [L.moveFeeLine(plan, { state: "checking" }, "5"), L.moveFeeLine(plan, { state: "ready", fee: { about: "2140", at_most: "3000" } }, "23786858")],
    ["Paid by CCVd76…pKnk in test LEZ. Checking how much…", "About 2,140 test LEZ, at most 3,000, paid by CCVd76…pKnk (it holds 23,786,858). The bridge's relay pays only for claims and burns."]);
  check("move result: done in a block / failed in words", [L.moveResultLine(plan, { state: "done", block: 28512 }), L.moveResultLine(plan, { state: "failed", problem: "Nothing was sent." }), L.moveResultLine(plan, null)],
    [{ kind: "done", text: "Moved 0.05 wETH (bridge v5) to 7wx3U7…LznR, in block 28512." }, { kind: "problem", text: "Nothing was sent." }, { kind: "", text: "" }]);
  // Every press gives feedback at once (the button's own words), and the screen ends in one plain result.
  check("move: Review says Checking the fee… at once", /label: moveScreen\.checking \? "Checking the fee…" : "Review"/.test(qml), true);
  check("move: Approve says Moving… at once", /label: moveScreen\.sending \? "Moving…"/.test(qml), true);
  check("move: the result line is the shared status line", /StatusLine \{ visible: moveScreen\.result\.text !== ""; kind: moveScreen\.result\.kind; text: moveScreen\.result\.text \}/.test(qml), true);
  check("move: offered only with the module's feature", /readonly property bool moveCan: namesNet === "0\.4" && moduleFeatures\.indexOf\("bridge_token_send"\) >= 0/.test(qml), true);
  check("move: the Move hint shows on Assets only with the feature on the ETH bridge", /visible: root\.walletTab === "assets" && root\.moveCan && root\.ethBridgeHere; font\.pixelSize: root\.px\(14\); text: "Move beside a wrapped token/.test(qml), true);
}

// Review 2026-11-19 (1, 2, 3): no second send from a late answer; a name's account pinned at the check; a sent move never said failed plainly.
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const busy = "The wallet is busy; still working.", none = "No answer from the wallet yet: it may still be working on it. Look before trying again.";
  check("move start failure: busy is a safe retry, no answer may have been taken, anything else a refusal",
    [L.moveStartFailure(busy, busy, none), L.moveStartFailure(none, busy, none), L.moveStartFailure("That account has never been used", busy, none)], ["busy", "unclear", "refused"]);
  check("move: an unclear start drops the review (no Approve again) and looks for the job", /if \(how === "unclear"\) \{[\s\S]{0,200}moveTurn\+\+\n\s*moveCheck = null[\s\S]{0,300}moveLookForSend\(plan, moveTurn\)/.test(qml), true);
  check("move: the look follows a running bridge_send job, else reloads the balances", /busy\.kind === "bridge_send" && busy\.id[\s\S]{0,300}moveFollowSoon\(\)[\s\S]{0,300}loadBridgeNet\(\)/.test(qml), true);
  const plan = { amount_shown: "0.5", symbol: "wETH", bridge_label: "bridge v5", to: "alice", to_name: "alice" };
  const acct = "Public/7wx3U7qMRWopjKXH67t9WpuNiNyB12pXUhB6CNA1LznR";
  const check0 = { args: ["B", "D", "0.5", "Public/F", "alice"], plan: plan, to_account: "", forwarded_to: "" };
  check("move: a name with no resolved account isn't sent", L.moveSendArgs(check0), null);
  check("move: sent to the account the check resolved, never the name", L.moveSendArgs(Object.assign({}, check0, { to_account: acct })), ["B", "D", "0.5", "Public/F", acct]);
  check("move: an account recipient goes as it was", L.moveSendArgs({ args: ["B", "D", "0.5", "Public/F", acct], plan: { to: acct } }), ["B", "D", "0.5", "Public/F", acct]);
  check("move: the sheet shows the account a name pays, and its forward", [L.moveToLine(plan, check0), L.moveToLine(plan, Object.assign({}, check0, { to_account: acct })), L.moveToLine(plan, Object.assign({}, check0, { to_account: acct, forwarded_to: "bob" }))],
    ["alice's public account (checking which…)", "alice's public account 7wx3U7…LznR", "alice's public account 7wx3U7…LznR: alice forwards to bob, so this pays bob"]);
  check("move: the result names the account paid", L.moveResultLine(Object.assign({}, plan, { paid: acct }), { state: "done", block: 9 }).text, "Moved 0.5 wETH (bridge v5) to alice's public account 7wx3U7…LznR, in block 9.");
  check("move: a sent but unconfirmed move is a wait, with its hash", L.moveResultLine(plan, { state: "unclear", problem: "The move was sent but isn't confirmed yet.", tx: "ab12" }), { kind: "waiting", text: "The move was sent but isn't confirmed yet. Its transaction: ab12." });
  check("move: Approve needs the resolved account", /enabledNow: root\.moveCheck !== null && root\.moveCheck\.state === "ready" && !moveScreen\.sending && Logic\.moveSendArgs\(root\.moveCheck\) !== null/.test(qml), true);
}

// Roadmap 9: the signed withdraw-to code's line on step 2.
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("signature line: signed / not signed / an older bridge module / nothing yet",
    [L.signatureLine({ signed: true }), L.signatureLine({ signed: false }), L.signatureLine({ words_text: "a · b · c · d" }), L.signatureLine(null)],
    [{ kind: "done", text: "Signed by this address on the bridge page. Still compare the four words." }, { kind: "", text: "Not signed: compare the four words." }, { kind: "", text: "" }, { kind: "", text: "" }]);
  check("signature line: the module's own text is never shown (fixed words)", L.signatureLine({ signed: true, signature_line: "<b>x</b>" }).text, L.SIGNED_LINE);
  const signed = "logoswd1qgqqqqqqqz4rdfa0hhceys6wnzytkg76umedzhh2vfrw6yrnluqczgjkarl95rrs7jk58am87gggjfsqht535d6mq4tkkf5zs4z4c03fwcyc7gyk9al6rl2784y0kuqyjsjx5e85ddvtkw89vjrfret5skh5wpew2mgaxaqrrdxnurahgfu6sjsm4xcna0";
  check("a signed code (198 characters) is taken whole from the box, a link or chat text", [L.sendBackCode(signed), L.sendBackCode("https://nameswallet.app/bridge/#" + signed.substr(0, 90) + "\n" + signed.substr(90)), L.addressBoxKey(" " + signed.toUpperCase() + " ")], [signed, signed, signed]);
  check("signature line: under the four words, as a status line", /StatusLine \{ readonly property var sig: Logic\.signatureLine\(root\.sbCheck\)/.test(qml), true);
}

// The UI issues of 2026-11-18 (item C).
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const notice = "This account was imported. Its bridge secrets come from this wallet's recovery phrase, so the phrase can finish a withdrawal; the account's own key is still needed to move what stays in it.";
  check("imported notice: in the card, plain, once", [L.importedNoticeLine({ account_notice: notice }), L.importedNoticeLine({ account_notice: "a\u202eb\n c" }), L.importedNoticeLine({}), L.importedNoticeLine(null)], [notice, "a b c", "", ""]);
  check("imported notice: shown in the card, not only under Details", /StatusLine \{ visible: text !== ""; kind: ""; text: Logic\.importedNoticeLine\(receiveScreen\.result\) \}/.test(qml) && !/receiveScreen\.result\.account_notice\) : ""/.test(qml), true);
  check("deposit secret: said once and truly", [L.receiveSecretLine({ account_notice: notice }).indexOf("recovery phrase") > 0 && L.receiveSecretLine({ account_notice: notice }).indexOf("own key") < 0, L.receiveSecretLine({}).indexOf("own key") > 0 && L.receiveSecretLine({}).indexOf("recovery phrase") < 0], [true, true]);
  check("the accounts are read again when Bridge to Ethereum or Move opens", /function openSendBack\(account, asset, focusId\) \{\n        walletView = "sendback"\n[^\n]*\n        loadAccounts\(\)/.test(qml) && /loadBackupStatus\(\)\n        loadAccounts\(\)\n        walletView = "bridgemove"/.test(qml), true);
  check("Bridge to Ethereum step 1: another bridge's balance said beside private accounts too", /visible: \(root\.sbSources\.length > 0 \|\| root\.sbPrivateSources\.length > 0\) && root\.sbElsewhere !== ""/.test(qml), true);
}

// E: the LEZ Bridge module's text on the bridge and claim screens is cleaned and drawn as plain text
// (LP0001 job B report: Hints default to AutoText, so markup in a remote message could render).
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  // names-safety-b (review finding 3): the cleaner drops < > & too; the hints are plain text as well.
  check("bridge text: hidden characters and markup characters gone", L.clean("<b>bad</b>\u202e\u200b ok"), "bbad/b ok");
  const hints = qml.split("\n").filter((l) => /Hint \{/.test(l) && /\.message|\.error\b|\.note\b|\.notice|\.reason|claimLine/.test(l));
  check("bridge text: every hint showing a module's message, error, note, notice or reason is plain text", hints.filter((l) => !/textFormat: Text\.PlainText/.test(l)).length, 0);
  check("bridge text: no raw String(…message) left in a hint", hints.filter((l) => /String\([^)]*\.(message|note|notice|reason) \|\| ""\)/.test(l)).length, 0);
  check("bridge text: the send-back check and plan errors are cleaned", /sbCheckError = e\.message \? sentence\(Logic\.clean\(e\.message\)\)/.test(qml) && /sbError = e\.message \? sentence\(Logic\.clean\(e\.message\)\)/.test(qml), true);
  check("bridge text: the claim's phases are plain and cleaned", /textFormat: Text\.PlainText\n[^\n]*\n[^\n]*\n[^\n]*Logic\.clean\(modelData\.hint\)/.test(qml), true);
}

// F: another app's burn shows a CHECKED Ethereum address when the names module could open its exit.
{
  const L = await import("./qml/logic.mjs");
  const checked = { burn_opening: { v: 1, checked: true, recipient: "0xb0275f9e94b2a437c834bf7dea5699f0b8707ec2", recipient_halves: ["0xb0275f9e94b2a437c834", "bf7dea5699f0b8707ec2"], words_text: "a · b · c · d" } };
  check("burn address: checked", L.burnAddressLine(checked), "Ethereum address: 0xb0275f9e94b2a437c834bf7dea5699f0b8707ec2, checked by this wallet against the burn's exit commitment, with the token and amount burned. Its four words: a · b · c · d. Compare them on the bridge page with that Ethereum wallet connected.");
  check("burn address: the relay fee is shown (review 2026-11-19)", [L.burnAddressLine({ burn_opening: Object.assign({}, checked.burn_opening, { max_relay_fee: "2000000000000000", max_relay_fee_text: "0.002 wETH", at_least_text: "0.998 wETH" }) }).endsWith(" A relay may keep up to 0.002 wETH; the address gets at least 0.998 wETH (less the vault's own fee)."),
    L.burnAddressLine({ burn_opening: Object.assign({}, checked.burn_opening, { max_relay_fee: "0", max_relay_fee_text: "0 wETH", at_least_text: "0.01 wETH" }) }).endsWith(" No relay fee: the address gets the whole 0.01 wETH (less the vault's own fee).")], [true, true]);
  check("burn address: halves only when checked", [L.burnAddressHalves(checked), L.burnAddressHalves({ burn_opening: { checked: false } }), L.burnAddressHalves({})], [["0xb0275f9e94b2a437c834", "bf7dea5699f0b8707ec2"], [], []]);
  check("burn address: unchecked says so, the module's why cleaned", L.burnAddressLine({ burn_opening: { v: 1, checked: false, why: "No opening.\u202e" } }), "Ethereum address: sealed in the burn's exit commitment; the wallet can't check it here. No opening.");
  check("burn address: an older request keeps the sheet's own line", [L.burnAddressLine({}), L.burnAddressLine(null)], ["", ""]);
  // Merge wallet-1119 (docs/wallet/burn-opening-sheet.patch on names-safety-b's burnDestination):
  // the sheet's last line is the checked one when there is one, else safety-b's two sealed lines.
  const burnReq = (extra) => Object.assign({ kind: "relayed_call", app: "other_app", account: "Public/5DNyon1w3jf4Ai2ANzLz1bYnrkeFwuoNRmTL48FTGGb7",
    sheet: { refused: false, warnings: ["w"], burn: { bridge: "B", bridge_label: "bridge v7", amount_text: "0.01", symbol: "wETH", exit: "0xe2ba7765d0fbf247044cb907a4c921c03ca316c6cfcb6323a6b5e2545ff3dfd5" } } }, extra);
  check("burn sheet: a checked opening is the address line, with or without the bridge's record above",
    [L.burnDestination(burnReq(checked))[3], L.burnDestination(burnReq(checked), true)[3]], [L.burnAddressLine(checked), L.burnAddressLine(checked)]);
  check("burn sheet: no opening keeps safety-b's sealed lines",
    [L.burnDestination(burnReq({}))[3].endsWith("so the wallet can't show or check it."), L.burnDestination(burnReq({}), true)[3].endsWith("the LEZ Bridge's record of it, not checked by this wallet.")], [true, true]);
  check("burn sheet: an unchecked opening says the module's why", L.burnDestination(burnReq({ burn_opening: { v: 1, checked: false, why: "No grant." } }))[3], "Ethereum address: sealed in the burn's exit commitment; the wallet can't check it here. No grant.");
}

// D: Import account.
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("import: the result line", [L.importResultLine({ account: "Public/7wx3U7qMRWopjKXH67t9WpuNiNyB12pXUhB6CNA1LznR", label: "Shop", notice: "Imported. Keep its key." }),
    L.importResultLine({ account: "Public/7wx3U7qMRWopjKXH67t9WpuNiNyB12pXUhB6CNA1LznR", notice: "" }), L.importResultLine(null)],
    ["Imported Shop (7wx3U7…LznR). Imported. Keep its key.", "Imported public account 7wx3U7…LznR. ", "Imported."]);
  check("import: the key field shows dots and is emptied as the import starts", /Field \{ id: importKeyField;[^}]*secret: true/.test(qml) && /try \{ importKeyField\.text = "" \} catch \(e\) \{\}\n        accountChange\("cli_account_import"/.test(qml), true);
  check("import: nothing pasted is logged by the app", /console\.log\([^)]*(importKeyField|asked|textOrFile)/.test(qml), false);
  check("import: the press says Importing… at once", /label: root\.accountsBusy \? "Importing…" : "Import it"/.test(qml), true);
  check("import: the warning and the recovery-phrase line are fixed words", [L.IMPORT_WARNING.indexOf("Anyone who sees it") > 0, L.IMPORT_COVER_LINE.indexOf("recovery phrase won't bring") > 0], [true, true]);
}

{
  const { SEND_BACK_FINISH_YOURSELF } = await import("./qml/logic.mjs");
  // Finishing a send-back needs no service of ours; sending it yourself links your address (rfp-022 release relayer).
  check("finish yourself: no service needed, anyone may send", [/without the bridge's service/.test(SEND_BACK_FINISH_YOURSELF), /anyone can send the release to the vault/.test(SEND_BACK_FINISH_YOURSELF)], [true, true]);
  check("finish yourself: the cost in words", /links that address to this send-back; a relayer avoids that\.$/.test(SEND_BACK_FINISH_YOURSELF), true);
  check("finish yourself: plain words", /official|lookup/i.test(SEND_BACK_FINISH_YOURSELF), false);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("finish yourself: under the release steps and beside the consent", [/SEND_BACK_RELEASE_STEPS\[1\] }\n\s*Hint {[^\n]*SEND_BACK_FINISH_YOURSELF/.test(qml), /SETTLE_CONSENT }\n\s*Hint {[^\n]*SEND_BACK_FINISH_YOURSELF/.test(qml)], [true, true]);
  // Merge wallet-1119: the relay's label is the bridge module's text, so it goes through Logic.clean (names-safety-b).
  check("relay label: cleaned where it is drawn", [/Logic\.clean\(RelayLine\.relayUsedLine\(/.test(qml), /value: root\.sbFocusStatus !== null \? Logic\.clean\(RelayLine\.relayUsed\(root\.sbFocusStatus\.relay\)\)/.test(qml)], [true, true]);
}


// ERC-20 as a first-class path (rfp-022 docs/ERC20-PATH.md): one token table per bridge, so any
// token the bridge registers (USDC, USDT, DAI, WETH …) is offered on Receive, Bridge to Ethereum and
// the card, not only wETH and dUSDC.
{
  const L = await import("./qml/logic.mjs");
  const ETH = "0x0000000000000000000000000000000000000000", USDT = "0x" + "11".repeat(20), DAI = "0x" + "da".repeat(20), DUSDC = "0xac207b9bfebf3ef7c26297ea6abadeeccc4aa71e";
  const D = (n, k) => String(n) + "0".repeat(k);
  // The bridge code's list (config().deployment.tokens), as a bridge added in Settings carries it.
  const dep = [
    { eth_token: ETH, symbol: "ETH", decimals: 18, definition: "DefEth", denoms: [D(1, 16), D(1, 17), D(1, 18)] },
    { eth_token: USDT, symbol: "USDT", decimals: 6, definition: "DefUsdt", denoms: [D(1, 8), D(1, 9), D(1, 10)] },
    { eth_token: DAI, symbol: "DAI", decimals: 18, definition: "DefDai", denoms: [D(1, 20), D(1, 21), D(1, 22)] },
  ];
  // registry() rows (both chains read): denominations with value and text, the vault's freeze.
  const reg = { tokens: [
    { symbol: "ETH", eth_token: ETH, decimals: 18, definition: "DefEth", denoms: [{ index: 0, value: D(1, 16), text: "0.01" }], freeze: { eth_deposits: false } },
    { symbol: "USDT", eth_token: USDT, decimals: 6, definition: "DefUsdt", denoms: [{ index: 0, value: D(1, 8), text: "100" }, { index: 1, value: D(1, 9), text: "1,000" }], freeze: { eth_deposits: true } },
  ] };
  check("wrapped symbol: ETH arrives as wETH, an ERC-20 keeps its symbol", [L.wrappedSymbol(ETH, "ETH"), L.wrappedSymbol(DUSDC, "dUSDC"), L.wrappedSymbol(USDT, "USDT")], ["wETH", "dUSDC", "USDT"]);
  const fromDep = L.bridgeTokens(null, dep);
  check("token table from the bridge code: symbol, card, decimals, amounts in their own decimals",
    fromDep.map((t) => [t.symbol, t.card, t.decimals, t.denoms.map((d) => d.text).join(" / ")]),
    [["ETH", "wETH", 18, "0.01 / 0.1 / 1"], ["USDT", "USDT", 6, "100 / 1,000 / 10,000"], ["DAI", "DAI", 18, "100 / 1,000 / 10,000"]]);
  const fromReg = L.bridgeTokens(reg, dep);
  check("token table from the registry wins over the code, with its freeze; a token the registry has no row for keeps the code's amounts",
    fromReg.map((t) => [t.symbol, t.frozen, t.denoms.length]), [["ETH", false, 1], ["USDT", true, 2], ["DAI", false, 3]]);
  check("token table without either: the fixed ETH and dUSDC", L.bridgeTokens(null, null).map((t) => [t.symbol, t.card, t.ethToken === ETH || t.ethToken === DUSDC]), [["ETH", "wETH", true], ["dUSDC", "dUSDC", true]]);
  // Receive from Ethereum.
  check("receive tokens: the bridge code's list when the registry can't be read", L.receiveTokens(null, dep).map((t) => t.symbol + ":" + t.denoms.map((d) => d.text).join("/")),
    ["ETH:0.01/0.1/1", "USDT:100/1,000/10,000", "DAI:100/1,000/10,000"]);
  check("receive tokens: the old fixed list without either", L.receiveTokens(null, null), L.RECEIVE_FALLBACK);
  const recv = L.receiveTokens(reg);
  check("receive token: the pressed one, a paused one falls back to ETH", [L.receiveTokenNow(recv, ETH), L.receiveTokenNow(recv, USDT), L.receiveTokenNow(L.receiveTokens(null, dep), DAI)], [ETH, ETH, DAI]);
  check("receive token: a bridge without ETH starts on its first token; none: empty",
    [L.receiveTokenNow(L.receiveTokens(null, dep.slice(1)), ETH), L.receiveTokenNow([], ETH), L.receiveTokenNow([{ symbol: "USDT", ethToken: USDT, frozen: true, denoms: [] }], USDT)], [USDT, "", ""]);
  check("receive: paused tokens are not offered and one line names them", [L.receiveTokensOpen(recv).map((t) => t.symbol), L.receivePausedLine(recv), L.receivePausedLine(L.receiveTokens(null, dep))],
    [["ETH"], "Deposits of USDT are paused on this bridge for now.", ""]);
  check("receive: the smallest amount of an ERC-20 is pre-selected", L.denomOrSmallest(L.receiveTokens(null, dep)[2].denoms, -1), 0);
  check("receive: an ERC-20's deposit step says approve first; ETH's is unchanged",
    [L.receiveDepositSteps("USDT", fromDep)[2], L.receiveDepositSteps("ETH", fromDep), L.receiveDepositSteps("dUSDC", null)[2]],
    ["Approve exactly the amount there, then deposit (your Ethereum wallet asks twice). Then come back here and press Check now.", L.RECEIVE_DEPOSIT_STEPS,
     "Approve exactly the amount there, then deposit (your Ethereum wallet asks twice). Then come back here and press Check now."]);
  // Bridge to Ethereum.
  const chosen = { program: "BrNew", release: "proof", tokens: fromDep };
  const usdtRow = (base) => ({ symbol: "USDT", bridge: "BrNew", base: base, decimals: 6, definition: "DefUsdt", ethToken: USDT });
  check("send back: a USDT balance on the chosen bridge is offered from its smallest amount",
    [L.sendBackOffer(usdtRow(D(1, 8)), chosen), L.sendBackOffer(usdtRow("99999999"), chosen), L.sendBackOffer(usdtRow(D(1, 8)), { program: "Other", release: "proof", tokens: fromDep })], [true, false, false]);
  check("send back: a DAI balance (18 decimals) by its definition", L.sendBackOffer({ symbol: "DAI", bridge: "BrNew", base: D(15, 19), definition: "DefDai" }, chosen), true);
  check("send back: a token the chosen bridge doesn't list is not offered", L.sendBackOffer({ symbol: "XYZ", bridge: "BrNew", base: D(1, 30), definition: "DefX" }, chosen), false);
  check("send back: amounts of USDT in its own decimals, only those held", L.sendBackAmounts(null, usdtRow("1500000000"), fromDep).map((d) => d.text + "@" + d.index), ["100@0", "1,000@1"]);
  check("send back: the registry's amounts for that token, matched by address", L.sendBackAmounts(reg, usdtRow(D(1, 10)), fromDep).map((d) => d.text), ["100", "1,000"]);
  check("send back: wETH and dUSDC unchanged without a table", [L.sendBackOffer({ symbol: "dUSDC", bridge: L.BRIDGE_V4_PROGRAM, base: "100000000" }), L.sendBackAmounts(null, { symbol: "wETH", base: D(1, 17) }).map((d) => d.text)],
    [true, ["0.01", "0.1"]]);
  check("send back: the bridge's symbol for a card symbol", [L.sendBackSymbol("wETH", fromDep), L.sendBackSymbol("USDT", fromDep), L.sendBackSymbol("DAI", fromDep), L.sendBackSymbol("wETH")], ["ETH", "USDT", "DAI", "ETH"]);
  const PRIV2 = "Private/yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z";
  const accts2 = [{ account: PRIV2, kind: "private" }];
  const held2 = [{ token_program: "T", holdings: [
    { account: PRIV2, symbol: "wETH", balance: D(1, 17), decimals: 18, definition: "DefEth" },
    { account: PRIV2, symbol: "USDT", balance: D(25, 7), decimals: 6, definition: "DefUsdt" },
    { account: PRIV2, symbol: "DAI", balance: "0", decimals: 18, definition: "DefDai" }] }];
  check("private send back: a row per token held, in its own decimals", L.privateSendBackSources(accts2, held2, fromDep).map((r) => r.symbol + " " + r.amount), ["wETH 0.1", "USDT 250"]);
  check("private send back: nothing listed: a row per token, every amount", L.privateSendBackSources(accts2, [], fromDep).map((r) => [r.symbol, r.asset.anyAmount]), [["wETH", true], ["USDT", true], ["DAI", true]]);
  check("private send back: every USDT amount when the balance is unknown", L.sendBackAmounts(null, L.privateSendBackSources(accts2, [], fromDep)[1].asset, fromDep).map((d) => d.text), ["100", "1,000", "10,000"]);
  // The card: a token the Names module names by its address gets the table's name.
  const read2 = { accounts: [{ account: "Public/" + "C".repeat(43), found: true, native: "5", tokens: [
    { symbol: USDT, eth_token: USDT, definition: "DefUsdt", amount: "100000000", decimals: 6, bridge: "BrNew" },
    { symbol: "0x" + "ab".repeat(20), eth_token: "0x" + "ab".repeat(20), definition: "DefOther", amount: "7", decimals: 0, bridge: "BrNew" },
    { symbol: "wETH", eth_token: ETH, definition: "DefEth", amount: D(1, 16), decimals: 18, bridge: "BrNew" }] }] };
  check("card: balances per token, an unknown token named from the table or shortened",
    L.bridgeNetRows(read2, null, fromDep)[0].assets.map((a) => a.symbol + " " + a.amount), ["LEZ 5", "USDT 100", "0xabab…abab 7", "wETH 0.01"]);
  check("card: the row keeps the Ethereum address for Send back", L.bridgeNetRows(read2, null, fromDep)[0].assets[1].ethToken, USDT);
  // The screen uses the table (Main.qml can't run here; its bindings are checked as text).
  const qml2 = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("screen: Receive asks for the token it shows (receiveTokenNow), never a fixed ETH",
    [/var token = Logic\.receiveTokenArg\(receiveTokenList, receiveTokenNow\)\n\s*var args = priv \? \[token, /.test(qml2), /Logic\.receiveTokenNow\(receiveTokenList, receiveToken\)/.test(qml2), /model: Logic\.receiveTokensOpen\(root\.receiveTokenList\)/.test(qml2)], [true, true, true]);
  check("screen: Bridge to Ethereum and the card read the chosen bridge's table",
    [/tokens: bridgeTokenTable \} : null/.test(qml2), /Logic\.sendBackToken\(sbAsset, bridgeTokenTable\), String\((sbDenom|index)\)/.test(qml2), /Logic\.sendBackAmounts\(receiveRegistry, sbAsset, bridgeTokenTable\)/.test(qml2),
     /Logic\.privateSendBackView\(cliAccounts, bridgedHoldings, bridgeTokenTable, /.test(qml2), /Logic\.bridgeNetRows\([^\n]*, bridgeTokenTable\)/.test(qml2)], [true, true, true, true, true]);
  check("screen: the deposit steps come from receiveDepositSteps", (qml2.match(/Logic\.receiveDepositSteps\(/g) || []).length, 2);
  const rows2 = L.privateSendBackSources(accts2, [], fromDep);
  check("private chips name their token, and only one is chosen at a time", [L.privateSourceLabel(rows2[1]), L.privateSourceLabel(L.privateSendBackSources(accts2, held2, fromDep)[0]),
    /label: Logic\.privateSourceLabel\(modelData\)\n\s*chosen: Logic\.sameSource\(root\.sbAccount, root\.sbAsset, modelData\)/.test(qml2)],
    ["yGrPEb…fe4Z · USDT · private", "yGrPEb…fe4Z · 0.1 wETH · private", true]);
  // wallet-1120, the M2 install of 2026-11-19: Bridge to Ethereum offered 0.01 wETH of a private
  // account whose 0.01 wETH an earlier send-back had burned (card: "Recorded on Ethereum · finish it").
  const sbList = [{ id: "sb-9", account: PRIV2, symbol: "ETH", amount: "0.01 ETH", stage: "recorded" }];
  const burns = L.sendBackBurns(sbList, {});
  check("burns: a recorded send-back is a landed burn of its account and token", burns, { [PRIV2 + "|ETH"]: "landed" });
  check("burns: the latest status wins; the symbol from the amount when the row has none",
    [L.sendBackBurns([{ id: "a", account: PRIV2, amount: "0.01 ETH", stage: "planned" }], { a: { stage: "burning" } }), L.sendBackBurns([{ id: "a", account: PRIV2, symbol: "ETH", stage: "planned" }], {}),
     L.sendBackBurns([{ id: "a", account: PRIV2, symbol: "ETH", stage: "released" }, { id: "b", account: PRIV2, symbol: "ETH", stage: "approve" }], {})],
    [{ [PRIV2 + "|ETH"]: "pending" }, {}, { [PRIV2 + "|ETH"]: "pending" }]);
  // 1. As on the M2: no token listing accepted yet, so the wallet can't read the account: its
  // wETH isn't offered at every amount any more (the burn landed); the tokens it never burned are.
  const m2 = L.privateSendBackView(accts2, [], fromDep, burns);
  check("M2: a landed burn and an unreadable balance: that token is held back, said, the others offered",
    [m2.rows.map((r) => r.symbol), m2.held, L.privateHeldUnread(m2.held), L.privateSendBackSources(accts2, [], fromDep, burns).length],
    [["USDT", "DAI"], [{ account: PRIV2, symbol: "wETH", why: "unread" }], true, 2]);
  check("M2: the line names the account and token", L.privateHeldLine(m2.held), "yGrPEb…fe4Z · wETH: a send-back already burned from it, and Names can't read what it holds now. Accept the LEZ Bridge's token listing to see it.");
  // 2. The listing accepted, its first read not made yet (the module's read was dropped when the
  // burn's private call ended): nothing offered yet, and the screen asks again.
  const listing = (read, rows) => [{ token_program: "T", app: "lez_bridge", definitions: ["DefEth", "DefUsdt", "DefDai"], read: read, updating: !read, error: null, holdings: rows }];
  const reading = L.privateSendBackView(accts2, listing(false, []), fromDep, burns);
  check("a read not made yet is not \"holds none\": nothing offered, reading", [reading.rows.length, reading.reading, reading.held.map((h) => h.why), L.privateHeldLine(reading.held)], [0, true, ["reading", "reading", "reading"], "Reading what your private accounts hold…"]);
  // 3. Read: it holds no wETH (burned) and nothing else: no chip at all, no every-amount fallback.
  const none = L.privateSendBackView(accts2, listing(true, [{ account: PRIV2, definition: "DefEth", symbol: "wETH", balance: "0", decimals: 18 }]), fromDep, burns);
  check("read as holding none: nothing offered", [none.rows.length, none.reading, none.held.length], [0, false, 0]);
  // 4. Read after the burn and it still holds some: offered, with what it holds.
  const more = L.privateSendBackView(accts2, listing(true, [{ account: PRIV2, definition: "DefEth", symbol: "wETH", balance: D(2, 16), decimals: 18 }]), fromDep, burns);
  check("read after a landed burn: what it holds now is offered", more.rows.map((r) => L.privateSourceLabel(r)), ["yGrPEb…fe4Z · 0.02 wETH · private"]);
  check("read after a landed burn: the amounts are capped by it", L.sendBackAmounts(null, more.rows[0].asset, fromDep).map((d) => d.text), ["0.01"]);
  // 5. A burn on its way: not offered even when the read still shows it (it is spent at the block).
  const onWay = L.sendBackBurns([{ id: "sb-10", account: PRIV2, symbol: "ETH", stage: "burning" }], {});
  const pending = L.privateSendBackView(accts2, listing(true, [{ account: PRIV2, definition: "DefEth", symbol: "wETH", balance: D(1, 16), decimals: 18 }]), fromDep, onWay);
  check("a burn on its way holds the token back", [pending.rows.length, pending.held, L.privateHeldLine(pending.held)],
    [0, [{ account: PRIV2, symbol: "wETH", why: "burning" }], "yGrPEb…fe4Z · wETH: a send-back's burn from it is on its way; it's offered again once that lands."]);
  // Without a bridge token table (an older bridge): the same two rules.
  const oldHeld = [{ token_program: "T", holdings: [{ account: PRIV2, account_kind: "private", symbol: "wETH", balance: D(1, 17), decimals: 18 }] }];
  check("no table: a landed burn holds back the every-amount row, a pending one the holding",
    [L.privateSendBackView(accts2, [], undefined, { [PRIV2 + "|ETH"]: "landed" }).held.map((h) => h.why), L.privateSendBackView(accts2, oldHeld, undefined, { [PRIV2 + "|ETH"]: "pending" }).rows.length,
     L.privateSendBackView(accts2, oldHeld, undefined, { [PRIV2 + "|ETH"]: "landed" }).rows.length], [["unread"], 0, 1]);
  // Planning checks the chosen account again, read just now: a burned holding stops before the sheet.
  const chosenEth = L.privateSendBackView(accts2, [], fromDep, {}).rows[0];
  check("plan check: the M2 case once the listing is read (holds none)", L.privateHoldingCheck(none, PRIV2, chosenEth.asset, D(1, 16)),
    { error: "This account holds no wETH now (it was read again just now). Nothing was done." });
  check("plan check: still enough, under way, less, a burn on its way",
    [L.privateHoldingCheck(more, PRIV2, chosenEth.asset, D(1, 16)), L.privateHoldingCheck(reading, PRIV2, chosenEth.asset, D(1, 16)).wait, L.privateHoldingCheck(more, PRIV2, chosenEth.asset, D(3, 16)).error,
     L.privateHoldingCheck(pending, PRIV2, chosenEth.asset, D(1, 16)).error, L.privateHoldingCheck(L.privateSendBackView(accts2, [], fromDep, {}), PRIV2, chosenEth.asset, D(1, 16))],
    [{ ok: true }, true, "This account holds 0.02 wETH now, less than that amount. Choose the amount again. Nothing was done.",
     "A send-back's burn from this account is on its way; send this one once it lands. Nothing was done.", { ok: true }]);
  check("token listing asked: the bridge's answers said",
    [L.listingAskedLine({ token_source: { accepted: true } }), L.listingAskedLine({ needs: "connect", token_source: { accepted: false } }), L.listingAskedLine({ token_source: { accepted: false, request: "r1" } }), L.listingAskedLine(null)],
    ["The token listing is accepted; reading what the account holds…", "Connect the LEZ Bridge to this wallet first (its app asks for that).", "The LEZ Bridge asked to list its tokens in this wallet: approve it in the sheet.", "The LEZ Bridge didn't ask to list its tokens. Nothing changed."]);
  check("screen: the private chips read the send-backs' burns, and the screen asks again while a read is being made",
    [/Logic\.privateSendBackView\(cliAccounts, bridgedHoldings, bridgeTokenTable, sbBurns\)/.test(qml2), /sbPrivateView\.reading/.test(qml2), /Logic\.privateHeldLine\(root\.sbPrivateView\.held\)/.test(qml2),
     /readonly property var sbBurns: sbCan && !sendBacksLoaded \? null : Logic\.sendBackBurns\(sendBacks, sbStatuses\)/.test(qml2), /if \(Logic\.bridgedReading\(value\) && !bridgedAgain\)/.test(qml2)], [true, true, true, true, true]);
  // The send-backs not read yet: nothing offered (the burned holding can't slip through meanwhile).
  const notYet = L.privateSendBackView(accts2, [], fromDep, null);
  check("plan check while the send-backs aren't read yet: wait", L.privateHoldingCheck(notYet, PRIV2, chosenEth.asset, D(1, 16)).wait, true);
  check("send-backs not read yet: nothing offered, reading", [notYet.rows.length, notYet.reading, L.privateHeldLine(notYet.held)], [0, true, "Reading what your private accounts hold…"]);
  // A listed source whose read failed and isn't being made again: can't be read (not "reading" for ever).
  const failedRead = [{ token_program: "T", definitions: ["DefEth", "DefUsdt", "DefDai"], read: false, updating: false, error: "the names CLI timed out", holdings: [] }];
  check("a failed read is unreadable, not reading: the landed-burn token held back, the rest at every amount",
    [L.privateSendBackView(accts2, failedRead, fromDep, burns).reading, L.privateSendBackView(accts2, failedRead, fromDep, burns).rows.map((r) => r.symbol), L.privateSendBackView(accts2, failedRead, fromDep, burns).held.map((h) => h.why)],
    [false, ["USDT", "DAI"], ["unread"]]);
  check("bridgedReading: only a read under way with none made", [L.bridgedReading(listing(false, [])), L.bridgedReading(failedRead), L.bridgedReading(listing(true, [])), L.bridgedReading(null)], [true, false, false, false]);
}


// review-branches-3, dimension erc20: tokens are known by their address or definition everywhere
// (never by symbol), "shown == submitted" by construction, a replaced choice is said, and the
// token table is built per token.
{
  const L = await import("./qml/logic.mjs");
  const qml3 = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const ETH = "0x0000000000000000000000000000000000000000", DUSDC = "0xac207b9bfebf3ef7c26297ea6abadeeccc4aa71e", WETH20 = "0x" + "c0".repeat(20), USDT = "0x" + "11".repeat(20);
  const D = (n, k) => String(n) + "0".repeat(k);
  // #1 (a): native ETH and an ERC-20 the bridge lists as "wETH": both arrive as card "wETH".
  const twoWeth = L.bridgeTokens(null, [
    { eth_token: ETH, symbol: "ETH", decimals: 18, definition: "DefNative", denoms: [D(1, 16), D(1, 17), D(1, 18)] },
    { eth_token: WETH20, symbol: "wETH", decimals: 18, definition: "DefWeth20", denoms: [D(1, 17), D(1, 18), D(1, 19)] }]);
  check("#1a both rows have the card wETH", twoWeth.map((t) => t.card), ["wETH", "wETH"]);
  const erc = { symbol: "wETH", bridge: "B", base: D(1, 19), decimals: 18, definition: "DefWeth20", ethToken: WETH20 };
  const native = { symbol: "wETH", bridge: "B", base: D(1, 18), decimals: 18, definition: "DefNative", ethToken: ETH };
  check("#1a the ERC-20 row: its own amounts, and its own address is what is submitted",
    [L.sendBackAmounts(null, erc, twoWeth).map((d) => d.text + "@" + d.index), L.sendBackToken(erc, twoWeth)], [["0.1@0", "1@1", "10@2"], WETH20]);
  check("#1a the native row: its own amounts and the zero address", [L.sendBackAmounts(null, native, twoWeth).map((d) => d.text), L.sendBackToken(native, twoWeth)], [["0.01", "0.1", "1"], ETH]);
  check("#1a the old symbol path sent ETH for both (the bug)", [L.sendBackSymbol("wETH", twoWeth), L.sendBackSymbol("wETH", twoWeth)], ["ETH", "ETH"]);
  check("#1a a card symbol two rows share finds no token for an asset with no ids", L.sendBackKnown({ symbol: "wETH", base: D(1, 19) }, twoWeth), null);
  // #1 (b): the bridge lists the demo USDC's address as "USDC"; the Names card calls it "dUSDC".
  const relabelled = L.bridgeTokens(null, [{ eth_token: DUSDC, symbol: "USDC", decimals: 6, definition: "DefU", denoms: [D(1, 8), D(1, 9)] }]);
  const named = { symbol: "dUSDC", bridge: "B", base: D(2, 8), decimals: 6, definition: "DefU", ethToken: DUSDC };
  check("#1b offered, with the bridge's amounts, and submitted by its address (the old path sent dUSDC, which the module refuses)",
    [L.sendBackOffer(named, { program: "B", release: "proof", tokens: relabelled }), L.sendBackAmounts(null, named, relabelled).map((d) => d.text), L.sendBackToken(named, relabelled), L.sendBackSymbol("dUSDC", relabelled)],
    [true, ["100"], DUSDC, "dUSDC"]);
  check("#1 an asset whose ids the table doesn't know is not offered (never matched by its symbol)",
    [L.sendBackKnown({ symbol: "USDC", definition: "Other", ethToken: USDT }, relabelled), L.sendBackToken({ symbol: "USDC", definition: "Other", ethToken: USDT }, relabelled)], [null, ""]);
  // #1: source rows and the chosen chip by token, not by card symbol.
  const blocks3 = [{ account: "Public/A", assets: [native, erc] }];
  const srcs3 = L.sendBackSources(blocks3, { program: "B", release: "proof", tokens: twoWeth });
  check("#1 two sources with the same card are two keys", srcs3.map((x) => x.key), ["Public/A|def:DefNative", "Public/A|def:DefWeth20"]);
  check("#1 only the pressed one is chosen", [L.sameSource("Public/A", erc, srcs3[1]), L.sameSource("Public/A", erc, srcs3[0]), L.sameSource("Public/B", erc, srcs3[1])], [true, false, false]);
  const PRIV3 = "Private/yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z";
  const held3 = [{ holdings: [{ account: PRIV3, symbol: "wETH", balance: D(1, 18), decimals: 18, definition: "DefNative" },
                               { account: PRIV3, symbol: "wETH", balance: D(1, 19), decimals: 18, definition: "DefWeth20" }] }];
  const priv3 = L.privateSendBackSources([{ account: PRIV3, kind: "private" }], held3, twoWeth);
  check("#1 a private account keeps both tokens of a shared card, each with its address", priv3.map((r) => [r.key, r.asset.ethToken, r.amount]),
    [[PRIV3 + "|def:DefNative", ETH, "1"], [PRIV3 + "|def:DefWeth20", WETH20, "10"]]);
  check("#1 the screen submits the token the amounts came from and chooses chips by token",
    [/bridgeCall\(Logic\.PRIVATE_BRIDGE\.sendBackPlan, \[Logic\.sendBackToken\(sbAsset, bridgeTokenTable\), /.test(qml3), (qml3.match(/chosen: Logic\.sameSource\(root\.sbAccount, root\.sbAsset, modelData\)/g) || []).length,
     /sendBackSymbol\(/.test(qml3)], [true, 2, false]);
  // #1 on Receive too: the deposit request is asked for by address; chips by key.
  const rt = L.receiveTokens(null, [{ eth_token: ETH, symbol: "ETH", decimals: 18, denoms: [D(1, 16)] }, { eth_token: WETH20, symbol: "ETH", decimals: 18, denoms: [D(1, 17)] }]);
  check("#1 Receive: two tokens with one symbol are two keys; the request names the address", [rt.map((t) => t.key), L.receiveTokenArg(rt, WETH20), L.receiveTokenArg(rt, ETH)], [[ETH, WETH20], WETH20, ETH]);
  check("#1 Receive: the screen sends receiveTokenArg and chooses chips by key",
    [/var token = Logic\.receiveTokenArg\(receiveTokenList, receiveTokenNow\)/.test(qml3), /chosen: root\.receiveTokenNow === Logic\.tokenKey\(modelData\)/.test(qml3), /\[receiveTokenNow, String\(receiveDenomNow\)/.test(qml3)], [true, true, false]);
  check("#1 the deposit step reads the code's own token address", [L.receiveDepositSteps({ symbol: "ETH", deposit: { eth_token: WETH20 } }, rt)[2].indexOf("Approve") === 0, L.receiveDepositSteps({ symbol: "ETH", deposit: { eth_token: ETH } }, rt)], [true, L.RECEIVE_DEPOSIT_STEPS]);
  // #3: a pressed token paused or dropped: the choice changes visibly, and the amount starts again.
  const before = L.receiveTokens({ tokens: [{ symbol: "ETH", eth_token: ETH, decimals: 18, denoms: [{ value: D(1, 16) }, { value: D(1, 17) }, { value: D(1, 18) }] },
                                            { symbol: "USDT", eth_token: USDT, decimals: 6, denoms: [{ value: D(1, 8) }, { value: D(1, 9) }, { value: D(1, 10) }] }] });
  const paused = L.receiveTokens({ tokens: [{ symbol: "ETH", eth_token: ETH, decimals: 18, denoms: [{ value: D(1, 16) }, { value: D(1, 17) }, { value: D(1, 18) }] },
                                            { symbol: "USDT", eth_token: USDT, decimals: 6, freeze: { eth_deposits: true }, denoms: [{ value: D(1, 8) }, { value: D(1, 9) }, { value: D(1, 10) }] }] });
  const dropped = L.receiveTokens({ tokens: [{ symbol: "ETH", eth_token: ETH, decimals: 18, denoms: [{ value: D(1, 16) }] }] });
  const delisted = L.receiveTokens({ tokens: [{ symbol: "ETH", eth_token: ETH, decimals: 18, denoms: [{ value: D(1, 16) }] }, { symbol: "USDT", eth_token: USDT, registered: false, decimals: 6, denoms: [{ value: D(1, 8) }] }] });
  check("#3 the pressed USDT, then paused / dropped / delisted: ETH, with the reason said",
    [L.receiveTokenNow(before, USDT), L.receiveTokenNow(paused, USDT), L.receiveSwitchNote(paused, USDT, ETH, true), L.receiveSwitchNote(dropped, USDT, ETH, true), L.receiveSwitchNote(delisted, USDT, ETH, true)],
    [USDT, ETH, "USDT deposits are paused on this bridge for now, so ETH is chosen instead, at its smallest amount. Choose again if you want another.",
     "The token you chose is no longer offered by this bridge, so ETH is chosen instead, at its smallest amount. Choose again if you want another.",
     "USDT is no longer accepted by this bridge's vault, so ETH is chosen instead, at its smallest amount. Choose again if you want another."]);
  check("#3 nothing said for the person's own press or when nothing was pressed", [L.receiveSwitchNote(paused, ETH, ETH, true), L.receiveSwitchNote(paused, USDT, ETH, false)], ["", ""]);
  check("#3 the screen: any change of the token asked for resets the amount and keeps the reason on screen",
    [/onReceiveTokenNowChanged: \{\n\s*receiveSwitched = Logic\.receiveSwitchNote\(receiveTokenList, receiveToken, receiveTokenNow, receivePressed\)\n\s*receiveDenom = -1/.test(qml3),
     /StatusLine \{ visible: text !== ""; kind: ""; text: root\.receiveSwitched \}/.test(qml3)], [true, true]);
  {
    // Writing receiveToken (what receiveTokenNow is made from) inside receiveTokenNow's own change
    // is a binding loop (Qt: "Binding loop detected for property receiveTokenNow", seen in the
    // ERC-20 renders): the replacement is written after the change, through Qt.callLater.
    const handler = (qml3.match(/onReceiveTokenNowChanged: \{[\s\S]*?\n    \}\n/) || [""])[0];
    check("#3 the replacement token is written after its own change (no binding loop)",
      [/Qt\.callLater\(function\(\) \{ if \(receiveTokenNow === now && receiveToken !== now\) receiveToken = now \}\)/.test(handler), /\n\s*receiveToken = receiveTokenNow/.test(handler)], [true, false]);
  }
  check("#3 with the reset, the old index 2 (10,000 USDT) becomes ETH's smallest, not 1 ETH", L.denomOrSmallest(paused.filter((t) => t.key === ETH)[0].denoms, -1), 0);
  // #4: the table per token; Receive is the same table.
  const depList = [{ eth_token: ETH, symbol: "ETH", decimals: 18, definition: "E", denoms: [D(2, 16), D(2, 17)] }, { eth_token: USDT, symbol: "USDT", decimals: 6, definition: "U", denoms: [D(1, 8), D(1, 9)] }];
  const regAll = (registered) => ({ tokens: [{ symbol: "ETH", eth_token: ETH, decimals: 18, registered: registered, denoms: [] }, { symbol: "USDT", eth_token: USDT, decimals: 6, registered: registered, denoms: [] }] });
  const names = (l) => l.map((t) => t.symbol + ":" + t.denoms.map((d) => d.text).join("/"));
  check("#4 every registry row empty, the vault not read: the code's amounts, in the table and in Receive alike",
    [names(L.bridgeTokens(regAll(null), depList)), names(L.receiveTokens(regAll(null), depList))], [["ETH:0.02/0.2", "USDT:100/1,000"], ["ETH:0.02/0.2", "USDT:100/1,000"]]);
  check("#4 every row empty, the vault read (registered false): nothing offered, in both", [names(L.bridgeTokens(regAll(false), depList)), names(L.receiveTokens(regAll(false), depList))], [[], []]);
  const oneEmpty = { tokens: [{ symbol: "ETH", eth_token: ETH, decimals: 18, registered: true, denoms: [{ value: D(2, 16) }] }, { symbol: "USDT", eth_token: USDT, decimals: 6, registered: true, denoms: [] }] };
  check("#4 one row empty with the vault read: that token left out, the other from the registry, in both", [names(L.bridgeTokens(oneEmpty, depList)), names(L.receiveTokens(oneEmpty, depList))], [["ETH:0.02"], ["ETH:0.02"]]);
  check("#4 the fixed list only with no registry and no bridge list", [names(L.bridgeTokens(null, null)), names(L.bridgeTokens(regAll(false), null)), names(L.bridgeTokens(null, []))],
    [["ETH:0.01/0.1/1", "dUSDC:100/1,000/10,000"], ["ETH:0.01/0.1/1", "dUSDC:100/1,000/10,000"], []]);
  check("#4 the screen derives Receive from the same inputs as the table", /readonly property var receiveTokenList: Logic\.receiveTokens\(receiveRegistry, bridgeDeploymentTokens\)/.test(qml3), true);
}

// wallet-1120: the LEZ Bridge next-1119b pins the release prover; a changed one is refused with
// code "prover_changed", and the Names app offers "Use this prover again" (same path, then one retry).
{
  const L = await import("./qml/logic.mjs");
  const twice2 = (o) => JSON.stringify(JSON.stringify(o));
  const r = L.bridgeReply(twice2({ success: false, value: null, error: "The release prover changed since it was set (/x/release-prover.sh), so this module didn't run it.", code: "prover_changed" }));
  check("prover changed: the code is passed on", [r.ok, r.kind, r.code, /changed since it was set/.test(r.error)], [false, "error", "prover_changed", true]);
  check("prover changed: no code is \"\"", L.bridgeReply(twice2({ success: false, value: null, error: "no" })).code, "");
  check("prover again: the bridge's set path, else the installed one",
    [L.proverAgainPath({ release_prover: ["/Volumes/x/release-prover.sh"] }), L.proverAgainPath({ release_prover: [] }), L.proverAgainPath(null), L.proverAgainPath({ release_prover: ["relative"] })],
    ["/Volumes/x/release-prover.sh", L.RELEASE_PROVER, L.RELEASE_PROVER, L.RELEASE_PROVER]);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("prover changed: bridgeCall hands the code on; sbProve shows it; the button sets the config's path then proves once",
    [/if \(failed\) failed\(r\.error, r\.kind, r\.code \|\| ""\)/.test(qml), /if \(code === Logic\.PROVER_CHANGED\)\n\s*sbProverChanged = sentence\(message\)/.test(qml),
     /var path = Logic\.proverAgainPath\(cfg\)\n\s*bridgeCall\("set_release_prover", \[JSON\.stringify\(\[path\]\)\]/.test(qml), /sbProverChanged = ""\n\s*sbProve\(\)\n/.test(qml),
     /onPressed: root\.sbProverAgain\(\)/.test(qml), /visible: root\.sbProverChanged !== ""/.test(qml)],
    [true, true, true, true, true, true]);
}

// Settings, Network (wallet-1121): the switch moved there, our LEZ 0.4 by default, a custom network
// by RPC URL + chain id, checked first.
{
  const L = await import("./qml/logic.mjs");
  const CHAIN = "2da7f7dfb6e51a28c942ea80391aa518253ec515e98d28cb4d83cc9e16ff5374";
  check("network choices: ours first, then 0.3, then custom", L.NETWORK_CHOICES.map((c) => c.id), ["lez-0.4", "lez-0.3", "custom"]);
  check("chain id typed: 0x and case", [L.chainIdTyped("  0x" + CHAIN.toUpperCase() + " "), L.chainIdTyped(CHAIN.slice(1)), L.chainIdTyped(""), L.chainIdTyped(CHAIN.slice(0, 63) + "g")], [CHAIN, "", "", ""]);
  check("chain short", L.chainShort(CHAIN), "2da7f7df…5374");
  check("default network file", [L.defaultNetworkFile(CHAIN), L.defaultNetworkFile("x")], ["https://nameswallet.app/networks/" + CHAIN + ".json", ""]);
  check("custom network problems, in order", [
    L.customNetworkProblem("", CHAIN, ""), L.customNetworkProblem("ftp://x", CHAIN, ""), L.customNetworkProblem("http://evil.example/", CHAIN, ""),
    L.customNetworkProblem("https://lez.example/", "", ""), L.customNetworkProblem("https://lez.example/", "abc", ""),
    L.customNetworkProblem("https://lez.example/", CHAIN, "file.json"), L.customNetworkProblem("https://lez.example/", CHAIN, ""),
    L.customNetworkProblem("http://127.0.0.1:3290", CHAIN, "https://x.example/n.json"), L.customNetworkProblem("https://a b/", CHAIN, "")],
    ["Enter the network's RPC URL.", "The RPC URL starts with https:// (http:// only for this computer).", "The RPC URL starts with https:// (http:// only for this computer).",
     "Enter the network's chain id.", "A chain id is 64 hex characters (0-9 and a-f).",
     "The network file's address starts with https:// (http:// only for this computer).", "", "", "The RPC URL starts with https:// (http:// only for this computer)."]);
  check("network name", [L.networkName("lez-0.4", null), L.networkName("custom", { name: "Reset chain" }), L.networkName("custom", null), L.networkName("lez-0.3", null)],
    ["the LEZ testnet", "Reset chain", "the LEZ testnet", "the old LEZ 0.3 testnet"]);
  check("a claimed name NFT in the history", [L.activityLine({ kind: "deed_claim", name: "turing", state: "done", at: 1 }).title], ["Claimed the NFT of turing"]);
  {
    const line = L.activityLine({ kind: "address_repair", name: "jefdiesel", from: "Public/FLBC4VrQ12UDpbG2ArnRgcwrZTz5cabKbT9oY1M7BE2Z", state: "done", at: 1 });
    check("a name Names pointed at its holder, in the history", [line.title, line.state, line.sign], ["jefdiesel now points at your account", "Done", ""]);
  }
  check("runs on, LEZ 0.4", [L.net04Html("lez-0.4", null), L.net04Html("custom", { name: "<b>x</b> & y" })], ["<b>LEZ 0.4</b> · LEZ testnet", "<b>LEZ 0.4</b> · &lt;b&gt;x&lt;/b&gt; &amp; y"]);
  check("catching up: how far", [L.catchingUpLine({ from: 30027, at: 33227, to: 38627 }), L.catchingUpLine(null), L.catchingUpLine({ from: 5, at: 5, to: 5 })], ["Your wallet is catching up with the chain: 3,200 of 8,600 blocks. Private balances, private claims and changing accounts wait for it. You can keep using the rest of Names.", "", ""]);
  check("reset line", [L.networkResetLine(0, "x", (t) => "t" + t), L.networkResetLine(90, "", (t) => "t" + t)], ["", "The LEZ testnet was reset at t90. What was held there before is gone; everything shown was read again."]);
  const found = { chain_id: CHAIN, rpc: "https://lez.nameswallet.app/", height: 33727, file_url: "https://nameswallet.app/networks/" + CHAIN + ".json", file_missing: false,
    registry: "6Yxj5k8AiuBSuMAYVQFGrYKjJGUSSaWWgoB9D9XXN3gA", bridge_programs: ["a", "b"], file: { nft_programs: [{ program: "p", label: "x" }], faucet: "https://lez.nameswallet.app/" }, in_use: false, differs: false, reset: null };
  check("found lines", L.networkFoundLines(found), ["Chain 2da7f7df…5374 · block 33,727 · RPC https://lez.nameswallet.app/", "Network file: https://nameswallet.app/networks/" + CHAIN + ".json",
    "LNS registry " + L.keyShown("6Yxj5k8AiuBSuMAYVQFGrYKjJGUSSaWWgoB9D9XXN3gA"), "2 bridges", "1 NFT program, added to Collectibles", "Test-LEZ faucet: https://lez.nameswallet.app/"]);
  check("found lines, no file for our own chain", L.networkFoundLines(Object.assign({}, found, { file_missing: true, file: null, bridge_programs: [] })).slice(1, 4),
    ["No network file is published for it: our LEZ 0.4's built-in ids are used.", "LNS registry " + L.keyShown("6Yxj5k8AiuBSuMAYVQFGrYKjJGUSSaWWgoB9D9XXN3gA"), "No bridges"]);
  check("check result: another network is offered", L.networkCheckResult(found), { line: "The RPC serves chain 2da7f7df…5374, the one you entered. Check the details, then switch.", kind: "done", offer: true });
  check("check result: the one in use, unchanged", L.networkCheckResult(Object.assign({}, found, { in_use: true })), { line: "Same chain, at block 33,727. Nothing has changed.", kind: "done", offer: false });
  check("check result: new ids in the file", L.networkCheckResult(Object.assign({}, found, { in_use: true, differs: true })).offer, true);
  check("check result: a reset that kept the chain id", L.networkCheckResult(Object.assign({}, found, { in_use: true, height: 12, reset: { before: 33727, now: 12 } })),
    { line: "This chain was reset: same chain id, but its block height went down (from 33,727 to 12). Everything shown was read again.", kind: "waiting", offer: false });
  check("nothing checked", L.networkCheckResult(null), { line: "", kind: "", offer: false });
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("the switch is in Settings only: no NetSwitch left, one network list", [/NetSwitch/.test(qml), (qml.match(/model: Logic\.NETWORK_CHOICES/g) || []).length], [false, 1]);
  check("our LEZ 0.4 is the app's default too", /property string namesNet: "0\.4"/.test(qml), true);
  check("a cold start reads LEZ 0.4 only once the module said its network", /readonly property bool bridgeNetOnView: configKnown && walletNet === "0\.4"/.test(qml), true);
  check("a reset seen by the balance read checks the network file too", /rereadAfterReset\(resetAt\)\n(\s*\/\/[^\n]*\n)*\s*checkNetworkNow\(\)/.test(qml), true);
  // Registry v8: every name has its tied NFT, so there is no claim button and no deed_tiers read.
  check("no NFT claim on v8: the card shows once resolve gives the name's nft",
    [/Claim NFT|deed_claim|deed_tiers|deedClaiming/.test(qml), /visible: root\.namesNet === "0\.4" && !!deedInfo\.deed/.test(qml), /FontLoader \{ id: gloockFont; source: "fonts\/Gloock-Regular\.ttf" \}/.test(qml)],
    [false, true, true]);
  check("every network button says what it is doing at once",
    [/label: root\.customChecking \? "Checking…" : "Check"/.test(qml), /root\.customSwitching \? "Switching…"/.test(qml), /label: root\.netChecking \? "Checking…" : "Check the network now"/.test(qml),
     /askLater\("network_custom", \[rpc, chain, file, false\]/.test(qml), /askLater\("network_custom", \[found\.rpc, found\.chain_id, found\.file_url, true\]/.test(qml)],
    [true, true, true, true, true]);
}

// A failed NFT-tier read says why and how to retry; null alone stays a wait.
check("a failed deed check says why, once, and how to retry", [
  deedCheckLine("jef", "the names CLI isn't installed; install Names first"),
  deedCheckLine("jef", "the read didn't finish."),
  deedCheckLine("jef", ""),
], [
  "Couldn't check whether jef can have an NFT: the names CLI isn't installed; install Names first. Open Names again to retry.",
  "Couldn't check whether jef can have an NFT: the read didn't finish. Open Names again to retry.",
  "Couldn't check whether jef can have an NFT: the check didn't finish. Open Names again to retry.",
]);
const deedQml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
check("the name NFT reads retry while busy, capped at 20", [
  /deedTries >= 20/.test(deedQml),
  /deed: Logic\.nameNftOf\(value\)/.test(deedQml),
], [true, true]);
check("nameNftOf: a v8 resolve answer's nft, in the card's shape", [
  nameNftOf({ nft: { token_id: "ab".repeat(32), token_account: "Public/X", program: "Public/Prog", shielded: true } }),
  nameNftOf({ nft: null }), nameNftOf(null), nameNftOf({ nft: { token_id: "" } }),
], [
  { definition: "ab".repeat(32), nft_program: "Prog", token_account: "Public/X", shielded: true }, null, null, null,
]);

{
  // Back to the app that asked, once its request is answered (basecamp.apps.launch).
  const { returnApp } = await import("./qml/logic.mjs");
  check("returnApp: a Basecamp app that asked", returnApp({ app: "vesting_ui", app_about: { window: "vesting_ui", title: "Vest" } }, 0), "vesting_ui");
  check("returnApp: stays when another request waits, or when that is not known", [returnApp({ app: "vesting_ui", app_about: { window: "vesting_ui" } }, 1), returnApp({ app: "vesting_ui", app_about: { window: "vesting_ui" } }, -1)], ["", ""]);
  check("returnApp: known core modules, this app, the host, nobody: nowhere",
    [returnApp({ app: "lez_bridge" }, 0), returnApp({ app: "names" }, 0), returnApp({ app: "names_ui" }, 0), returnApp({ app: "host" }, 0), returnApp({ app: "" }, 0), returnApp(null, 0)],
    ["", "", "", "", "", ""]);
}

{
  // After an answer that didn't come back (a call's 20 s in Basecamp), or a refusal: the outcome.
  const { answerOutcome, activityLine } = await import("./qml/logic.mjs");
  const call = (state, extra) => Object.assign({ id: "r1", app: "vesting_ui", kind: "call", state }, extra || {});
  check("outcome: a call sent after the host gave up → back, 'Sent for Vest.'",
    answerOutcome(call("done", { tx: "5f1f" }), true, "Vest"), { settled: true, back: true, tone: false, notice: "Sent for Vest." });
  check("outcome: a call that failed → stay, the whole reason",
    answerOutcome(call("failed", { error: "Names Wallet needs an update to send this", problem: "this call reads the network clock, which needs the names tool 0.18 or later (this one says names 0.17.0); nothing was sent" }), true, "Vest"),
    { settled: true, back: false, tone: true, failure: true, notice: "Couldn't send it for Vest: this call reads the network clock, which needs the names tool 0.18 or later (this one says names 0.17.0); nothing was sent" });
  // Sent but not in a block yet, or refused because this account's last send still waits (the
  // testnet stopped at block 18510, 2026-12-15): amber, back to the app, no red sheet.
  const hash = "f1a80d08cc2001f6e7316b9dc6763a8b713dcce9168a3ac476d31711eb054fbb";
  const pendingNonce = "The names CLI failed: Sequencer client error: Refused by the mempool: Account nameswalletss · 27KREuzK…dE7F's nonce 269 is already pending.";
  check("outcome: sent, not in a block yet → amber, back",
    answerOutcome(call("failed", { problem: hash + " was sent but not confirmed in a block yet; check Activity before retrying" }), true, "ChunkTech"),
    { settled: true, back: true, tone: "waiting", notice: "Sent for ChunkTech, waiting for the testnet to put it in a block. ChunkTech will carry on once it lands." });
  check("outcome: the account's last send still waits → amber, back, the account named",
    answerOutcome(call("failed", { problem: pendingNonce }), true, "ChunkTech"),
    { settled: true, back: true, tone: "waiting", notice: "Your last send from nameswalletss · 27KREuzK…dE7F is still waiting for a block. Try again once it lands (check Activity)." });
  {
    // Where Names stands under a request's result (Jef was left on Collectibles, 2026-12-15).
    const { requestPage } = await import("./qml/logic.mjs");
    check("request page: a name's page, Activity, Collectibles, or stay", [
      requestPage({ kind: "set_text", action: "register_and_set", name: "internet-anonymity-over" }),
      requestPage({ kind: "set_text", name: "Alice.lez" }),
      requestPage({ kind: "set_text", name: "" }),
      requestPage({ kind: "calls" }), requestPage({ kind: "call" }), requestPage({ kind: "transfer", asset_kind: "token" }),
      requestPage({ kind: "relayed_call" }), requestPage({ kind: "private_call" }),
      requestPage({ kind: "nft_transfers" }),
      requestPage({ kind: "connect" }), requestPage({ kind: "secret" }), requestPage({ kind: "programs" }), requestPage(null),
    ], [
      { section: "search", view: "", name: "internet-anonymity-over" },
      { section: "search", view: "", name: "alice" },
      { section: "wallet", view: "names", name: "" },
      { section: "activity", view: "", name: "" }, { section: "activity", view: "", name: "" }, { section: "activity", view: "", name: "" },
      { section: "activity", view: "", name: "" }, { section: "activity", view: "", name: "" },
      { section: "collectibles", view: "", name: "" },
      null, null, null, null,
    ]);
    const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
    check("the request's page is shown before its result is said, on every answer path",
      [/showRequestPage\(request\)\n\s+if \(approve && appIsOwn\(request\) && \(request\.own === "wrap"/.test(qml),
       /showRequestPage\(f\.request\)\n[^\n]*\n\s+if \(next\.failure === true\)/.test(qml),
       /showRequestPage\(\{ kind: "calls", app: it\.requester \}\)/.test(qml)],
      [true, true, true]);
  }
  {
    // A page change with an undefined, empty or unknown target is refused (QML would refuse it on
    // the string property and leave the last page up) and falls back to the name's page, else the
    // Wallet's home (Jef: "the target is undefined", 2026-12-15).
    const { navTarget } = await import("./qml/logic.mjs");
    check("page targets: known ones pass, bad ones fall back", [
      navTarget("section", "activity"), navTarget("view", "names"),
      navTarget("section", undefined), navTarget("section", ""), navTarget("section", "nowhere"), navTarget("view", undefined),
      navTarget("section", undefined, "internet-anonymity-over"), navTarget("view", null, "Alice.lez"), navTarget("section", undefined, "not a name!"),
    ], [
      { ok: true, section: "activity", view: "", name: "" }, { ok: true, section: "wallet", view: "names", name: "" },
      { ok: false, section: "wallet", view: "home", name: "" }, { ok: false, section: "wallet", view: "home", name: "" },
      { ok: false, section: "wallet", view: "home", name: "" }, { ok: false, section: "wallet", view: "home", name: "" },
      { ok: false, section: "search", view: "", name: "internet-anonymity-over" }, { ok: false, section: "search", view: "", name: "alice" },
      { ok: false, section: "wallet", view: "home", name: "" },
    ]);
    const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
    const sections = [...new Set([...qml.matchAll(/section (?:===|!==|=) "([a-z_-]+)"/g)].map((m) => m[1]))].sort();
    const views = [...new Set([...qml.matchAll(/walletView (?:===|!==|=) "([a-z_-]+)"/g)].map((m) => m[1]))].sort();
    const L = await import("./qml/logic.mjs");
    check("every section and Wallet view Main.qml uses is a known target",
      [sections.filter((x) => L.SECTIONS.indexOf(x) < 0), views.filter((x) => L.WALLET_VIEWS.indexOf(x) < 0)], [[], []]);
    check("go, openWallet, show and openNftItem refuse a bad target and log it",
      [/function go\(which, name\) \{\n\s+var to = Logic\.navTarget\("section", which, name\)/.test(qml),
       /function openWallet\(view, name\) \{\n\s+var to = Logic\.navTarget\("view", view, name\)/.test(qml),
       /function show\(name\) \{\n(\s+\/\/[^\n]*\n)+\s+if \(typeof name !== "string" \|\| name\.trim\(\) === ""\) \{\n\s+badTarget\("show", name\)/.test(qml),
       /function openNftItem\(item\) \{\n\s+if \(item === undefined \|\| item === null/.test(qml),
       /\bsection = which\b/.test(qml), /walletView = view \|\| "home"/.test(qml)],
      [true, true, true, true, false, false]);
  }
  {
    const { blockWaitNotice, callProblemShown } = await import("./qml/logic.mjs");
    check("block wait: other problems are not a wait; an unnamed account is 'this account'",
      [blockWaitNotice("refused: Program violated execution rules", "Vest"), blockWaitNotice("nonce 3 is already pending", ""), blockWaitNotice("", "")],
      [null, "Your last send from this account is still waiting for a block. Try again once it lands (check Activity).", null]);
    check("failure sheet words for both, the chain's words under Details",
      [callProblemShown(pendingNonce), callProblemShown(hash + " was sent but not confirmed in a block yet; check Activity before retrying").plain],
      [{ plain: "Your last send from nameswalletss · 27KREuzK…dE7F is still waiting for a block. Try again once it lands (check Activity).", raw: pendingNonce },
       "It was sent and is waiting for the testnet to put it in a block. Check Activity before trying again."]);
  }
  {
    const { followUpLine } = await import("./qml/logic.mjs");
    check("follow-up line: register and point, set only, none",
      [followUpLine({ kind: "set_text", action: "register_and_set", name: "mycat", key: "cid" }),
       followUpLine({ kind: "set_text", action: "set_text", name: "mycat", key: "avatar" }),
       followUpLine(undefined), followUpLine({ kind: "transfer", name: "x", key: "cid" })],
      ["Register mycat if it's free (paid from your main public account, as when you register it yourself) and point it at the stored file (its cid record). Nothing else is asked of you.",
       "Change mycat: set its avatar record. Nothing else is asked of you.", "", ""]);
  }
  check("outcome: rejected → back; still pending → not settled; unread → not settled",
    [answerOutcome(call("rejected"), false, "Vest").back, answerOutcome(call("pending"), true, "Vest").settled, answerOutcome(null, true, "Vest").settled],
    [true, false, false]);
  check("outcome: access given, a payment running → back, no notice",
    [answerOutcome({ kind: "connect", state: "approved" }, true, "Vest"), answerOutcome({ kind: "transfer", state: "running" }, true, "Vest")].map((o) => [o.settled, o.back, o.notice]),
    [[true, true, ""], [true, true, ""]]);
  const label = (app) => (app === "vesting_ui" ? "Vest" : app);
  check("History: a call sent for an app",
    ((l) => [l.title, /signed by .*46nzn/.test(l.sub), /dddd$/.test(l.sub)])(activityLine({ kind: "app_call", chain: "lez", app: "vesting_ui", from: "Public/46nznTKzGokjcH", state: "done", tx: "5f1fdfa2aaaabbbbccccdddd", at: 1 }, 2000, "", label)),
    ["Sent for Vest", true, true]);
  check("History: a call that failed says why",
    ((l) => [l.title, l.sub])(activityLine({ kind: "app_call", chain: "lez", app: "vesting_ui", state: "failed", problem: "this call reads the network clock, which needs the names tool 0.18 or later; nothing was sent", at: 1 }, 2000, "", label)),
    ["Couldn't send for Vest", "This call reads the network clock, which needs the names tool 0.18 or later; nothing was sent."]);
}

{
  // LNS names for the accounts a request shows: confirmed (reverse) names only, never ".lez".
  const { reverseShown, accountIdsIn, namedAccount, withAccountNames, callProblemShown, activityLine } = await import("./qml/logic.mjs");
  const JEF = "Bawxwq9oWvP4n8L2TzK3RcY7Hd5Fs1gJm6aEkNq9mu7", JEF04 = "CCVd76TkQ2wXnL8pR4sY9bH3jF6mZ1cA7dE5gKpKnk", PDA = "Br87Hh5PNBmY15RirvPb22RUtyMjfWaC12ARTnobKpjU";
  check("reverseShown: a name, its .lez dropped; nothing, a bad name or nothing at all: none",
    [reverseShown({ name: "jefdiesel", display: "jefdiesel.lez" }), reverseShown({ name: "jef04.lez" }), reverseShown(null), reverseShown({ name: "Jef Diesel" }), reverseShown({ name: "x".repeat(33) }), reverseShown({ name: "a\u202Eb" })],
    ["jefdiesel", "jef04", "", "", "", ""]);
  // Deep review B3: a Private/<id> is left out, so its name is never asked of the network.
  check("accountIdsIn: each public ID once, without its kind; never a private one",
    accountIdsIn(`["Public/${JEF}","Private/${JEF04}"] Reads ${PDA} and Public/${JEF} again; 2kgxMA…HeM2 is short`), [JEF, PDA]);
  {
    const qml = (await import("node:fs")).readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
    // B3: the NFT item page never reads a private owner's name.
    check("Main.qml: nftReadOwner skips a private owner", /function nftReadOwner\(\) \{\s*var id = nftItemOwnerId\s*\/\/[^\n]*\n\s*if \(nftItemRow !== null && nftItemRow\.isPrivate\)\s*return/.test(qml), true);
    // B4: the names read are the network's own: forgotten on a switch, a late answer dropped.
    const sw = qml.indexOf("        namesNet = net\n");
    check("Main.qml: a network switch forgets the accounts' names", sw > 0 && qml.lastIndexOf("accountNames = ({})", sw) > qml.lastIndexOf("function ", sw), true);
    check("Main.qml: a reverse answer is taken only on its own network", qml.includes('askLater("reverse", [id], onNet(function(value) {'), true);
  }
  const names = { [JEF]: "jefdiesel", [JEF04]: "jef04", [PDA]: "" };
  check("namedAccount: name · short ID, whatever its kind; no name, nothing",
    [namedAccount("Public/" + JEF, names), namedAccount(JEF04, names), namedAccount("Public/" + PDA, names), namedAccount("Public/Zzz", names), namedAccount("Public/" + JEF, null)],
    ["jefdiesel · Bawxwq9o…9mu7", "jef04 · CCVd76Tk…pKnk".replace("pKnk", JEF04.slice(-4)), "", "", ""]);
  check("withAccountNames: only accounts with a name are written by it",
    withAccountNames(`Reads or writes 2kgxMA…HeM2's own account Public/${PDA}; pays Public/${JEF}.`, names),
    `Reads or writes 2kgxMA…HeM2's own account Public/${PDA}; pays jefdiesel · Bawxwq9o…9mu7.`);

  const { accountNameMap } = await import("./qml/logic.mjs");
  const mine = [{ name: "jef04", owner: "Public/" + JEF04 }, { name: "zed", owner: "Public/" + JEF }, { name: "jefdiesel", owner: "Public/" + JEF }, { name: "old", owner: "Public/" + PDA, lapsed: true }, { name: "Bad Name", owner: "Public/" + PDA }];
  check("accountNameMap: the main name an account holds; else the first by name; lapsed and bad left out; a reverse name first",
    [accountNameMap({}, mine, "jefdiesel"), accountNameMap({}, mine, ""), accountNameMap({ [JEF04]: "jef04x", [PDA]: "" }, mine, "jefdiesel")],
    [{ [JEF04]: "jef04", [JEF]: "jefdiesel" }, { [JEF04]: "jef04", [JEF]: "jefdiesel" }, { [JEF04]: "jef04x", [JEF]: "jefdiesel" }]);
  check("accountNameMap: another first by name when the main name is elsewhere", accountNameMap({}, [{ name: "zed", owner: "Public/" + JEF }, { name: "abe", owner: "Public/" + JEF }], "jef04"), { [JEF]: "abe" });

  // A refused call in plain words; the raw text kept for Details.
  const refusedRaw = "the names CLI failed: Error: refused: Program violated execution rules";
  check("program refused → plain, raw under Details", callProblemShown(refusedRaw),
    { plain: "The program refused it when the wallet tried it first: usually the account doesn't hold enough LEZ for the amount and the fee. Nothing was sent; no fee was paid.", raw: refusedRaw });
  check("short of the fee reserve → plain",
    callProblemShown(`the names CLI failed: Error: Public/${JEF} holds 107000; this takes 1111000, and about 5000 more is held for the fee while it runs`).plain,
    "The account doesn't hold enough LEZ for this and the fee held while it runs. Nothing was sent; no fee was paid.");
  check("another trial-run refusal → plain", callProblemShown("Error: refused: something else").plain, "The wallet's trial run of this call failed, so it wasn't sent. Nothing was sent; no fee was paid.");
  check("already plain words stay, as a sentence; nothing → a line",
    [callProblemShown("this call reads the network clock, which needs the names tool 0.18 or later; nothing was sent"), callProblemShown("")],
    [{ plain: "This call reads the network clock, which needs the names tool 0.18 or later; nothing was sent.", raw: "" }, { plain: "It wasn't sent.", raw: "" }]);
  check("History: a refused call in plain words",
    activityLine({ kind: "app_call", app: "vesting_ui", state: "failed", problem: refusedRaw, at: 1 }, 2000, "", (a) => "Vest").sub.indexOf("The program refused it") === 0, true);
}

// 0.18.6 UX: registration & release activity rows, My names progress line, first-receive key.
{
  const { activityLine, registerProgressLine, publicReceivingKey, FIRST_RECEIVE_KEY_NOTE } = await import("./qml/logic.mjs");
  const ACC = "Public/FLBC4VrQ12UDpbG2ArnRgcwrZTz5cabKbT9oY1M7BE2Z";
  const commitPaid = activityLine({ kind: "name_commit", chain: "lez", from: ACC, name: "alice", fee: { paid: "4200" }, state: "done", at: 1 }, 2000);
  check("activity: name_commit with recorded fee", [commitPaid.title, commitPaid.amount, commitPaid.sign, commitPaid.state], ["Committed alice", "4,200", "-", "Done"]);
  const commitNoFee = activityLine({ kind: "name_commit", chain: "lez", from: ACC, name: "alice", fee: null, state: "done", at: 1 }, 2000);
  check("activity: name_commit without fee invents no amount", [commitNoFee.title, commitNoFee.amount, commitNoFee.sign], ["Committed alice", "", ""]);
  const revealDone = activityLine({ kind: "name_reveal", chain: "lez", from: ACC, name: "alice", amount: "1000000", charge: "deposit", fee: { paid: "5100" }, state: "done", at: 1 }, 2000);
  check("activity: name_reveal with deposit and tx fee",
    [revealDone.title, revealDone.amount, revealDone.sign, revealDone.sub.includes("deposit held"), revealDone.sub.includes("fee 5,100"), revealDone.state],
    ["Registered alice", "1,005,100", "-", true, true, "Done"]);
  const revealRefused = activityLine({ kind: "name_reveal", chain: "lez", from: ACC, name: "alice", state: "failed", problem: "alice is already registered", at: 1 }, 2000);
  check("activity: name_reveal refused says what was lost and why",
    [revealRefused.title, revealRefused.state, revealRefused.tone, revealRefused.amount, revealRefused.sign, revealRefused.sub.includes("Deposit not taken; only the commitment fee was spent")],
    ["Reveal refused for alice", "Refused", "bad", "", "", true]);
  const revealExpired = activityLine({ kind: "name_reveal", chain: "lez", from: ACC, name: "alice", state: "expired", problem: "the 24-hour reveal window passed before the reveal was sent", at: 1 }, 2000);
  check("activity: name_reveal expired says what was lost and why",
    [revealExpired.title, revealExpired.state, revealExpired.tone, revealExpired.amount, revealExpired.sign, revealExpired.sub.includes("Deposit not taken; only the commitment fee was spent")],
    ["Registration expired for alice", "Expired", "warn", "", "", true]);
  const released = activityLine({ kind: "name_release", chain: "lez", to: ACC, from: ACC, name: "alice", amount: "1000000", fee: { paid: "3000" }, state: "done", at: 1 }, 2000);
  check("activity: name_release shows deposit refunded",
    [released.title, released.amount, released.sign, released.sub.includes("deposit refunded"), released.sub.includes("fee 3,000"), released.state],
    ["Released alice", "1,000,000", "+", true, true, "Done"]);

  check("registerProgressLine: pending shows Step 1 of 2 sent with HH:MM",
    registerProgressLine({ name: "alice", ready_at: 1700000000000 }, () => "14:25", null),
    "Step 1 of 2 sent. Finishing at 14:25. Keep Names open.");
  check("registerProgressLine: result shown after reveal lands",
    registerProgressLine({ name: "alice", ready_at: 1700000000000 }, () => "14:25", { text: "alice is yours.", kind: "done" }),
    "alice is yours.");

  const KEY = "a".repeat(64);
  const accts = [{ account: ACC, kind: "public", balance: "0", public_key: KEY }];
  check("publicReceivingKey: never-used public account returns key; used or private returns empty",
    [publicReceivingKey(accts, ACC, "0"), publicReceivingKey(accts, ACC, "500"), publicReceivingKey(accts, ACC, "0", true), publicReceivingKey(accts, "Private/xyz", "0"), FIRST_RECEIVE_KEY_NOTE.includes("initial key")],
    [KEY, "", "", "", true]);

  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml: My names uses registerProgressLine and Receive shows FIRST_RECEIVE_KEY_NOTE",
    [qml.includes("Logic.registerProgressLine("), qml.includes("Logic.FIRST_RECEIVE_KEY_NOTE")], [true, true]);
}

// 0.18.6, what a new user hit (24 Nov): spends shown as a minus, a stopped registration says
// why, an arrival told once, no "free" for a call that pays a network fee.
{
  const { activityLine: line, activityDeduped, registerFailedLine } = await import("./qml/logic.mjs");
  const deed = line({ kind: "deed_claim", name: "jefmacbook", state: "done", at: 1, fee: { about: "1248088", at_most: "2094948", paid: "1246360" } }, 2000);
  check("a deed claim's fee leaves the balance, shown as a minus", [deed.amount, deed.sign, /free/.test(deed.sub)], ["1,246,360", "-", false]);
  const reveal = line({ kind: "name_reveal", name: "a", state: "done", at: 1, amount: "1000000", fee: { paid: "1448680" } }, 2000);
  check("a registration shows its deposit plus its fee as a minus", [reveal.amount, reveal.sign], ["2,448,680", "-"]);
  const sending = line({ kind: "deed_claim", name: "a", state: "sending", at: 1, fee: { about: "5" } }, 2000);
  check("nothing shown as spent while it is still sending", sending.amount, "");
  const arrived = line({ kind: "arrived", chain: "lez", to: "Public/X", amount: "5000000", state: "arrived", at: 1 }, 2000);
  check("an arrival keeps its plus", [arrived.amount, arrived.sign], ["5,000,000", "+"]);
  check("a stopped registration short of funds says how much more",
    registerFailedLine("Public/39P holds 2195104; this takes 1000000, and about 2427426 more is held for the fee while it runs"),
    "Not enough to finish: needs about 1,232,322 more. Add funds, then press Register on it again.");
  check("a stopped registration with another reason says it",
    registerFailedLine("Error: the commitment expired\nmore"), "Didn't register: the commitment expired. Press Register on it to try again.");
  check("a stopped registration with no reason recorded", registerFailedLine(""), "Didn't register. Press Register on it to try again.");
  const zone = { kind: "arrived", chain: "lez", zone: "bridge-0.4", to: "Public/X", amount: "5000000", at: 1795540200 };
  const net = { kind: "arrived", chain: "lez-0.4", network: "bridge-0.4", to: "Public/X", amount: "5000000", at: 1795540258 };
  const later = { kind: "arrived", chain: "lez-0.4", network: "bridge-0.4", to: "Public/X", amount: "5000000", at: 1795549258 };
  check("one arrival seen by both watchers is listed once", activityDeduped([net, zone]).length, 1);
  check("a second arrival hours later is still listed", activityDeduped([later, net, zone]).length, 2);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("no button or hint calls a fee-paying call free", [/Claim NFT \(free\)"/.test(qml), /Free: only gas/.test(qml)], [false, false]);
}

// 0.18.6 UX Round 2: enough-to-finish precheck (item 7), failedNameLine (item 8), actionFeeNote (item 9),
// and spend-in-amount-column edge cases (item 1b).
{
  const { activityLine, subDigitsOrZero: subDigits, registerHold, registerHoldNote, registerShortfall, failedNameLine, actionFeeNote } = await import("./qml/logic.mjs");
  const ACC = "Public/FLBC4VrQ12UDpbG2ArnRgcwrZTz5cabKbT9oY1M7BE2Z";

  const split = activityLine({ kind: "split", chain: "logos", from: "ab".repeat(32), amount: "1000000", fee: "2018", state: "in_block", at: 1 }, 2000);
  check("activity: split puts only its fee in amount column as minus", [split.amount, split.sign], ["2,018", "-"]);
  const tokenSend = activityLine({ kind: "token_send", chain: "lez", from: ACC, to: ACC, amount: "50", fee: { paid: "5000" }, state: "done", at: 1 }, 2000);
  check("activity: token_send never adds LEZ fee to token units", [tokenSend.amount, tokenSend.sign], ["50", "-"]);

  check("subDigits", [subDigits("5455000", "2195104"), subDigits("100", "100"), subDigits("50", "100"), subDigits("340282366920938463463374607431768211455", "1")],
    ["3259896", "0", "0", "340282366920938463463374607431768211454"]);
  const regQ = { base_fee_exec: 8, base_fee_stor: 8, next_base_fee_exec_ceiling: 9, next_base_fee_stor_ceiling: 9 };
  check("registerHold: unchecked, checked, custom limit, and null quote",
    [registerHold({}, regQ), registerHold({ run: true }, regQ).reveal, registerHold({ unchecked_gas_limit: { register: "630000" } }, regQ).reveal, registerHold({}, null)],
    [{ reveal: "8518608", commit: "242496", fees: "2349000", limit: "945000" }, "4266108", "5683608", null]);
  const roundOk = registerShortfall("12897027", { deposit: "1000000" }, { unchecked_max_fee: { register: "38080000" } }, regQ);
  check("registerShortfall ignores unchecked_max_fee cap and accepts 12.9M at base fee 8",
    [roundOk.enough, roundOk.needed, roundOk.line],
    [true, "9761104", ""]);
  const roundShort = registerShortfall("9000000", { deposit: "1000000" }, {}, regQ);
  check("registerShortfall explains need, fees, and held-and-given-back without 38M cap",
    [
      roundShort.enough,
      roundShort.short,
      roundShort.line.includes("needs about 9,761,104 LEZ and holds 9,000,000"),
      roundShort.line.includes("given back"),
      roundShort.line.includes("38,080,000"),
    ],
    [false, "761104", true, true, false]);
  check("registerHoldNote explains hold and fee",
    [registerHoldNote({}, regQ), registerHoldNote({}, null)],
    ["Registering holds about 8,519,000 LEZ for a few minutes; all but the fee (about 2,349,000) comes back.", ""]);

  check("failedNameLine: CLI two-part fee reserve shortfall",
    failedNameLine({ name: "alice", failed: true, state: "NOT registered: Public/X holds 2195104; this takes 1000000, and about 2427426 more is held for the fee while it runs" }),
    "Not enough to finish: needs about 1,232,322 more. Add funds and register it again.");
  check("failedNameLine: module shortfall passes through",
    failedNameLine({ name: "alice", failed: true, state: "NOT registered: Public/X holds 2195104; this takes 5455000" }),
    "Not enough to finish: needs 3,259,896 more. Add funds and register it again.");
  check("failedNameLine: already registered",
    failedNameLine({ name: "alice", failed: true, state: "NOT registered: alice is already registered" }),
    "Already registered to someone else. Pick another name.");
  check("failedNameLine: expired window",
    failedNameLine({ name: "alice", failed: true, state: "NOT registered: the 24-hour reveal window passed" }),
    "The 24-hour window passed before it finished. Register it again.");
  check("failedNameLine: empty fallback still explains and gives next step",
    failedNameLine({ name: "alice", failed: true, state: "" }),
    "Registration stopped before it finished. Open it to try again.");

  check("actionFeeNote: a public registration, from the chain's base fee and both steps' cycles",
    actionFeeNote({ base_fee_exec: 8, public_transfer: { about: "4088", at_most: "6464000" } }, { unchecked_max_fee: { register: "38080000" } }, "register", false),
    "Network fee: about 2,349,000, for both steps.");
  check("actionFeeNote: a deed claim", actionFeeNote({ base_fee_exec: 8 }, null, "deed", false), "Network fee: about 1,229,000.");
  check("actionFeeNote never shows the tool's cap as a fee", actionFeeNote(null, { unchecked_max_fee: { register: "38080000" } }, "register", false), "Plus a network fee.");
  check("actionFeeNote: a private call uses the private estimate",
    actionFeeNote({ private_transfer: { about: "3169135" } }, null, "change", true), "Network fee: about 3,169,135.");

  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml Round 2: uses registerShortfall, failedNameLine, actionFeeNote; no bare didn't register or take it back for free",
    [
      qml.includes("Logic.registerShortfall("),
      qml.includes("Logic.failedNameLine("),
      qml.includes("Logic.actionFeeNote("),
      !qml.includes('"didn\'t register"'),
      !qml.includes("take it back for free"),
    ],
    [true, true, true, true, true]);
}

// LEZ 0.4 LNS registry v8 helpers: exact decimal-string 2.5% fee split (no BigInt),
// registration/renewal pricing, grace/re-release wording, subname & listing validation, discover=off.
import { divCeil40, saleSplit, termLabel, quotePrice, graceAndPremiumText, discoverIsOff, subnameLabelProblem, listingPriceProblem } from "./qml/logic.mjs";
{
  const logicSource = readFileSync(new URL("./qml/logic.mjs", import.meta.url), "utf8");
  check("no BigInt in logic.mjs", /\bBigInt\b/.test(logicSource), false);
  check("no BigInt literals in logic.mjs", /(^|[^\w.])\d+n\b/m.test(logicSource.replace(/\/\/.*$/gm, "")), false);

  check("divCeil40 boundaries", [divCeil40("0"), divCeil40("1"), divCeil40("39"), divCeil40("40"), divCeil40("41"), divCeil40("1000"), divCeil40("bad")],
    ["0", "1", "1", "1", "2", "25", null]);
  check("saleSplit boundaries", [saleSplit("39"), saleSplit("40"), saleSplit("41"), saleSplit("1000")], [
    null,
    { price: "40", fee: "1", seller: "39" },
    { price: "41", fee: "2", seller: "39" },
    { price: "1000", fee: "25", seller: "975" },
  ]);
  const maxSplit = saleSplit(AMOUNT_MAX);
  check("saleSplit 128-bit AMOUNT_MAX exact", maxSplit, {
    price: AMOUNT_MAX,
    fee: "8507059173023461586584365185794205287",
    seller: "331775307747915001876790242245974006168",
  });
  check("saleSplit 128-bit sums back to AMOUNT_MAX", addDigits(maxSplit.fee, maxSplit.seller), AMOUNT_MAX);

  check("termLabel", ["30d", "1y", "5y", "permanent"].map(termLabel), ["30 days", "1 year", "5 years", "Permanent"]);

  const feeQuoteV8 = {
    mode: "fee",
    term: "1y",
    base_price: "500000",
    rerelease_premium: "250000",
    prices: { "30d": "100000", "1y": "500000", "5y": "2000000", "permanent": "10000000" },
  };
  check("quotePrice fee with premium", quotePrice(feeQuoteV8, "5y"), { mode: "fee", base: "2000000", premium: "250000", total: "2250000", label: "5 years" });
  check("quotePrice deposit mode", quotePrice({ mode: "deposit", deposit: "1000000" }, "1y"), { mode: "deposit", base: "1000000", premium: "0", total: "1000000", label: "1 year" });

  const now = 1794200000000;
  check("graceAndPremiumText permanent", graceAndPremiumText({ permanent: true, never: true }, now), "Permanent — never expires");
  check("graceAndPremiumText in grace", graceAndPremiumText({ in_grace: true, grace_ends: now + 86400 * 1000 * 5 }, now), "In 30-day grace period (5.0 days left to renew before re-release).");
  check("graceAndPremiumText lapsed", graceAndPremiumText({ lapsed: true, in_grace: false }, now), "Lapsed — after grace, anyone can register it with a 21-day falling re-release premium.");
  check("graceAndPremiumText active", graceAndPremiumText({ expires: now + 86400 * 1000 * 10 }, now), "Active (10.0 days remaining)");

  check("discoverIsOff", [discoverIsOff({ discover_off: true }), discoverIsOff({ texts: { discover: "OFF" } }), discoverIsOff({ texts: { discover: "on" } }), discoverIsOff(null)], [true, true, false, false]);

  check("subnameLabelProblem good", ["blog", "a", "my-sub-1"].map(subnameLabelProblem), ["", "", ""]);
  check("subnameLabelProblem bad", ["", "-bad", "bad-", "a--b", "a.b", "a".repeat(33)].map((s) => subnameLabelProblem(s) !== ""), [true, true, true, true, true, true]);

  check("listingPriceProblem", [listingPriceProblem("40"), listingPriceProblem("1,000"), listingPriceProblem("39"), listingPriceProblem("0"), listingPriceProblem("1,5")].map((p) => p === ""), [true, true, false, false, false]);
  check("listingPriceProblem min message", listingPriceProblem("39"), "The minimum listing price is 40.");

  const v8Now = 1794205600000;
  check("activityLine v8 kinds", [
    activityLine({ kind: "renew", chain: "lez", name: "ada", term: "5y", amount: "2000000", state: "done", at: 1794200000 }, v8Now).title,
    activityLine({ kind: "list", chain: "lez", name: "ada", amount: "10000", state: "done", at: 1794200000 }, v8Now).title,
    activityLine({ kind: "cancel", chain: "lez", name: "ada", state: "done", at: 1794200000 }, v8Now).title,
    activityLine({ kind: "buy", chain: "lez", name: "ada", amount: "10000", state: "done", at: 1794200000 }, v8Now).title,
    activityLine({ kind: "transfer_via_nft", chain: "lez", name: "ada", to: "Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk", state: "done", at: 1794200000 }, v8Now).title,
    activityLine({ kind: "subname_create", chain: "lez", name: "blog.ada", state: "done", at: 1794200000 }, v8Now).title,
    activityLine({ kind: "subname_revoke", chain: "lez", name: "blog.ada", state: "done", at: 1794200000 }, v8Now).title,
    activityLine({ kind: "subname_sale", chain: "lez", name: "ada", state: "done", at: 1794200000 }, v8Now).title,
    activityLine({ kind: "subname_buy", chain: "lez", name: "blog.ada", state: "done", at: 1794200000 }, v8Now).title,
    activityLine({ kind: "set_discover", chain: "lez", name: "ada", state: "done", at: 1794200000 }, v8Now).title,
  ], [
    "Renewed ada",
    "Listed ada for sale",
    "Cancelled listing for ada",
    "Bought ada",
    "Transferred ada via NFT",
    "Created subname blog.ada",
    "Revoked subname blog.ada",
    "Updated subname sales for ada",
    "Bought subname blog.ada",
    "Updated site listing for ada",
  ]);
}

// Names 0.19: the move-to-LEZ-testnet rows.
{
  const L = await import("./qml/logic.mjs");
  const rows = L.handoverRows([{ name: "jefdiesel.lez" }, { name: "jef05" }, "web", { name: "jef05" }], { jef05: "done", web: "missing" }, { jefdiesel: "sent" });
  check("handover rows", rows.map((r) => [r.name, r.state]), [["jefdiesel", "waiting"], ["jef05", "done"], ["web", "missing"]]);
  check("handover failed", L.handoverRows(["a"], {}, { a: "failed: no funds" })[0], { name: "a", state: "failed", line: "Didn't go through: no funds" });
  check("handover todo", L.handoverRows(["b"], null, null)[0].state, "todo");
  check("handover junk", L.handoverRows(null, null, null), []);
}

// LEZ v0.4.1 payment addresses (`lezpay:<id>+<66-hex>`), shared recipient parsing, and receive card.
{
  const L = await import("./qml/logic.mjs");
  const key7 = "00" + "07".repeat(32);
  const key8 = "00" + "08".repeat(32);
  const id7 = "N2k68narJVM21VGmt8V6nM5o9E38ASXxAwvLZzt7XjE";

  // Exact LEZ v0.4.1 derivation (`AccountId::for_initial_key`) and round-trip encode/parse.
  check("keyAccountId matches LEZ v0.4.1 vector", L.keyAccountId(key7), id7);
  const addr7 = L.encodePaymentAddress("Public/" + id7, key7);
  check("encodePaymentAddress produces lezpay:<id>+<key>", addr7, "lezpay:" + id7 + "+" + key7);
  const parsed = L.parsePaymentAddress(addr7);
  check("parsePaymentAddress round-trip", parsed, {
    ok: true,
    account: id7,
    publicAccount: "Public/" + id7,
    key: key7,
    encoded: addr7,
  });

  // Uppercase hex normalizes on parse; mismatch and bad key tag (0x01) are refused.
  check("parsePaymentAddress normalizes uppercase hex", L.parsePaymentAddress("  lezpay:" + id7 + "+" + key7.toUpperCase() + "  ").encoded, addr7);
  const mismatched = "lezpay:" + id7 + "+" + key8;
  check("parsePaymentAddress refuses mismatch", L.parsePaymentAddress(mismatched).ok, false);
  check("parsePaymentAddress mismatch message", L.parsePaymentAddress(mismatched).error.toLowerCase().includes("mismatch"), true);
  check("encodePaymentAddress refuses mismatch", L.encodePaymentAddress(id7, key8), "");
  check("parsePaymentAddress refuses non-Schnorr tag 0x01", L.parsePaymentAddress("lezpay:" + id7 + "+01" + "07".repeat(32)).ok, false);

  // Shared parseRecipient handles payment address, Public/<id>, LNS names, Private/<id>, and bare IDs.
  check("parseRecipient pay_address", L.parseRecipient(addr7).kind, "pay_address");
  check("parseRecipient mismatch refused", L.parseRecipient(mismatched).kind, "invalid");
  check("parseRecipient Public/<id>", L.parseRecipient("Public/" + id7), { kind: "public", account: id7, publicAccount: "Public/" + id7 });
  check("parseRecipient bare ID with acceptBarePublic", L.parseRecipient(id7, { acceptBarePublic: true }), { kind: "public", account: id7, publicAccount: "Public/" + id7, bare: true });
  check("parseRecipient bare ID without opt", L.parseRecipient(id7).kind, "invalid");
  check("parseRecipient Private/<id>", L.parseRecipient("Private/" + id7).kind, "private");
  check("parseRecipient LNS names", ["Alice.LEZ", "@jef", "lns://Blog.Alice"].map((s) => L.parseRecipient(s)), [
    { kind: "name", name: "alice" },
    { kind: "name", name: "jef" },
    { kind: "name", name: "blog.alice" },
  ]);
  check("UNSEEN_ACCOUNT_MSG starts with expected guidance", L.UNSEEN_ACCOUNT_MSG,
    "This account is new on LEZ: ask for its initial key (66 characters starting 00) and paste that instead.");

  // Receive card helper: uses cliAccounts or cliStatus, self-checks key, never exposes private keys.
  const fromAccounts = L.receiveAddressInfo("Public/" + id7, [{ account: "Public/" + id7, kind: "public", public_key: key7 }], null);
  check("receiveAddressInfo from cliAccounts", fromAccounts, { shortAddress: "Public/" + id7, paymentAddress: addr7, publicKey: key7 });
  const fromStatus = L.receiveAddressInfo("Public/" + id7, [], { "public": id7, public_key: key7, payment_address: addr7 });
  check("receiveAddressInfo from cliStatus fallback", fromStatus, { shortAddress: "Public/" + id7, paymentAddress: addr7, publicKey: key7 });
  const badKeyCard = L.receiveAddressInfo("Public/" + id7, [{ account: "Public/" + id7, kind: "public", public_key: key8 }], null);
  check("receiveAddressInfo refuses mismatched key", badKeyCard, { shortAddress: "Public/" + id7, paymentAddress: "", publicKey: "" });
  const privCard = L.receiveAddressInfo("Private/" + id7, [{ account: "Private/" + id7, kind: "private", public_key: key7 }], null);
  check("receiveAddressInfo ignores private accounts", privCard, { shortAddress: "", paymentAddress: "", publicKey: "" });

  // mergeCliStatus preserves public_key and payment_address for same public account on same net.
  const merged = L.mergeCliStatus(
    { net: "0.4", wallet: true, "public": id7, public_key: key7, payment_address: addr7 },
    { net: "0.4", wallet: true, "public": id7, public_key: null, payment_address: null }
  );
  check("mergeCliStatus preserves payment_address", [merged.public_key, merged.payment_address], [key7, addr7]);

  // Main.qml integration checks: Wallet home card, Receive screen, and Send box use shared helpers.
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml uses receiveAddressInfo, parseRecipient, and 0.19.8 initial-key wording", [
    qml.includes("Logic.receiveAddressInfo("),
    qml.includes("Logic.parseRecipient("),
    qml.includes("Logic.recipientReviewLabel("),
    qml.includes('"Your account"'),
    qml.includes('"Initial key (needed for the first payment to a new account)"'),
    qml.includes('"Paste an initial key"'),
  ], [true, true, true, true, true, true]);
}

// 0.19.4: the payment address's account check against a real LEZ v0.4.1 account (Jef's).
{
  const L = await import("./qml/logic.mjs");
  const key = "00c3b6b9fdc006ef7f069b42b876fdea0dd30acfbc5d004097bf8606bc05c25392";
  check("payment address: id from key (LEZ for_initial_key)", L.keyAccountId(key), "7tMze4k9NfRgHEqoUhDrPKX8p2Lw7HYhZPYCZuCwQXTo");
  check("payment address: encodes", L.encodePaymentAddress("7tMze4k9NfRgHEqoUhDrPKX8p2Lw7HYhZPYCZuCwQXTo", key), "lezpay:7tMze4k9NfRgHEqoUhDrPKX8p2Lw7HYhZPYCZuCwQXTo+" + key);
}

// 0.19.5: the bridge's wait is the node's finality (slot − lib_slot, 1 s slots),
// bridge rows flip to Arrived on LEZ 0.4, lez-0.4.1 deduplicates with bridge-0.4,
// and Main.qml exposes Bridge from Logos inline on 0.4.1.
{
  const L = await import("./qml/logic.mjs");
  check("finality from the node", [L.setFinality({ slot: 2286493, lib_slot: 2247925 }), L.setFinality({}), L.setFinality({ slot: 100, lib_slot: 99 })], [11, 11, 1]);
  L.setFinality({ slot: 43200, lib_slot: 1 });

  const now = 1792000000000;
  const KEY = "7a6223abde07c0c278d203973fd233ab3e47b2bfa53c8ed3d74d5f453a552a2a";
  const base04 = { kind: "bridge", chain: "logos", zone: "lez-0.4.1", from: KEY, to: "Public/7tMze4k9NfRgHEqoUhDrPKX8p2Lw7HYhZPYCZuCwQXTo", amount: "5000000", hash: "ab".repeat(32), at: now - 60000 };
  check("bridge sending with hash uses finality hours", L.activityLine(Object.assign({}, base04, { state: "sending" }), now, "", undefined, false, 7).state, "On its way — LEZ credits it once the Logos block is final (about 7 h)");
  check("bridge in_block uses finality hours", L.activityLine(Object.assign({}, base04, { state: "in_block" }), now, "", undefined, false, 7).state, "On its way — LEZ credits it once the Logos block is final (about 7 h)");
  check("bridge flips to Arrived on LEZ 0.4", L.activityLine(Object.assign({}, base04, { state: "arrived" }), now, "", undefined, false, 7).state, "Arrived on LEZ 0.4");

  // #11: lez-0.4.1 zone arrivals deduplicate against bridge-0.4 arrivals.
  const deduped04 = L.activityDeduped([
    { id: "z1", kind: "arrived", chain: "lez", zone: "lez-0.4.1", to: "Public/A", amount: "5000000", at: 1000 },
    { id: "b1", kind: "arrived", chain: "lez-0.4", network: "bridge-0.4", to: "Public/A", amount: "5000000", at: 1005 },
  ]);
  check("activityDeduped matches lez-0.4.1 with bridge-0.4", deduped04.map((e) => e.id), ["z1"]);

  // Main.qml static checks for 0.19.5 Bridge from Logos & LEZ 0.4 Send fixes.
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml 0.19.5 Bridge from Logos & Send checks", [
    // 0.21.6: named for what it is (it bridges; it isn't a faucet).
    qml.includes('text: "Bridge LEZ from Logos"'),
    qml.includes('"Show the plan"'),
    qml.includes('"Deposit"'),
    qml.includes('label: "Bridge LEZ from Logos"'),
    qml.includes('visible: root.walletTab === "bridge" && !root.ethBridgeHere'),
    // 0.22: with the profile's tokens, for whole-unit token moves.
    qml.includes('Logic.activityLine(act.entry, Math.max(root.clockTick, Date.now()), act.account, root.appShown, false, root.finalityHours, root.knownTokens)'),
    qml.includes('visible: root.sendKind !== "chain" && root.namesNet !== "0.4" && root.sendToName() && !root.sendFromPrivate'),
  ], [true, true, true, true, true, true, true]);
}

// 0.19.6: #8 handover end-to-end polling/busy/account-pick/job-adoption, #12 public registration
// timing text, #13 LEZ 0.4 public token-to-name flag, #14 recovery phrase URL & clipboard cleanup.
{
  const L = await import("./qml/logic.mjs");
  // #14: phraseDefaultFile normalizes trailing slashes and handles empty folders cleanly.
  check("phraseDefaultFile normalizes trailing slash", [
    L.phraseDefaultFile("file:///Users/alice/Documents"),
    L.phraseDefaultFile("file:///Users/alice/Documents/"),
    L.phraseDefaultFile("file:///Users/alice/Documents///"),
    L.phraseDefaultFile(""),
    L.phraseDefaultFile(null),
  ], [
    "file:///Users/alice/Documents/names-wallet-recovery-phrase.txt",
    "file:///Users/alice/Documents/names-wallet-recovery-phrase.txt",
    "file:///Users/alice/Documents/names-wallet-recovery-phrase.txt",
    "",
    "",
  ]);

  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  // #8: handover end-to-end checks.
  check("Main.qml #8 handover polling, busy retry, account pick, and job adoption", [
    qml.includes('againWhenFree("handover_status", handoverPoll)'),
    qml.includes('againWhenFree("handover_send", handoverMove)'),
    qml.includes("function selectHandoverTo(account)"),
    qml.includes("onPressed: root.selectHandoverTo(modelData)"),
    qml.includes('job.kind === "handover"'),
    qml.includes('job.kind !== "handover"'),
  ], [true, true, true, true, true, true]);

  // #12: public registration timing text (5-min wait, 1-min reveal window).
  check("Main.qml #12 public registration timing text", [
    qml.includes("From a public account (5-min commit wait)"),
    // 0.21.9: no "reveal within 1 minute" (the transaction's time check, not a deadline).
    qml.includes("step 2 goes out by itself about 5 minutes after step 1") && !qml.includes("reveal within 1 minute"),
    qml.includes("Logic.commitSentLine(name, Logic.termLabel(term), value ? value.wait_minutes : 5)"),
  ], [true, true, true]);

  // #13: tokenSend passes toPublic on LEZ 0.4 for LNS names.
  check("Main.qml #13 tokenSend sets toPublic for LEZ 0.4 names",
    qml.includes('var toPublic = namesNet === "0.4" && !/^Public\\//.test(to) && !/^Private\\//.test(to)'), true);

  // #14: recovery phrase clipboard cleared on early dismiss and destruction, default file via helper.
  check("Main.qml #14 recovery phrase clipboard and selectedFile", [
    qml.includes("Component.onDestruction: clearPhraseClipboard()"),
    qml.includes("phraseClipboardClear.stop()"),
    qml.includes("root.clearPhraseClipboard(); root.recoveryPhrase = \"\""),
    qml.includes("Logic.phraseDefaultFile(d.currentFolder)"),
    qml.includes('selectedFile: currentFolder + "/names-wallet-recovery-phrase.txt"'),
  ], [true, true, true, true, false]);

  // Version 0.21.2 in Main.qml and metadata.json.
  check("Main.qml version: app 0.26.15, module 0.26.13", [
    qml.includes('readonly property string neededModule: "0.26.13"'),
    qml.includes('readonly property string appVersion: "0.26.15"'),
  ], [true, true]);
}

// 0.19.8: bare 66-hex initial keys (both LEZ v0.4.1 test vectors), review label, and wording.
{
  const L = await import("./qml/logic.mjs");
  const vectors = [
    ["00c3b6b9fdc006ef7f069b42b876fdea0dd30acfbc5d004097bf8606bc05c25392", "7tMze4k9NfRgHEqoUhDrPKX8p2Lw7HYhZPYCZuCwQXTo", "Account 7tMz\u2026QXTo (from its initial key)"],
    ["0076aff540f4779a07f12786512bdab028d484115a002317a4aab8638cae6b5cd2", "Gs7xQVtzpgkbGRAxFatQKH8AHJX9uqLJJX3jDMTwzkNA", "Account Gs7x\u2026zkNA (from its initial key)"],
  ];
  for (const [keyHex, wantId, wantReview] of vectors) {
    check("keyAccountId vector " + wantId.slice(0, 4), L.keyAccountId(keyHex), wantId);
    check("parseInitialKey vector " + wantId.slice(0, 4), L.parseInitialKey("  " + keyHex.toUpperCase() + "  "), {
      ok: true,
      account: wantId,
      publicAccount: "Public/" + wantId,
      key: keyHex,
    });
    check("parseRecipient bare initial key " + wantId.slice(0, 4), L.parseRecipient(keyHex), {
      kind: "initial_key",
      account: wantId,
      publicAccount: "Public/" + wantId,
      key: keyHex,
    });
    check("recipientReviewLabel bare initial key " + wantId.slice(0, 4), L.recipientReviewLabel(keyHex), wantReview);
    const legacy = L.encodePaymentAddress(wantId, keyHex);
    check("parseRecipient legacy lezpay still works " + wantId.slice(0, 4), L.parseRecipient(legacy).kind, "pay_address");
    check("recipientReviewLabel legacy lezpay " + wantId.slice(0, 4), L.recipientReviewLabel(legacy), wantReview);
  }
  check("parseInitialKey refuses non-00 tag", L.parseInitialKey("01" + "07".repeat(32)).ok, false);
  check("parseRecipient refuses non-00 bare 66-hex", L.parseRecipient("01" + "07".repeat(32)).kind, "invalid");
  check("recipientReviewLabel Public/<id>", L.recipientReviewLabel("Public/Gs7xQVtzpgkbGRAxFatQKH8AHJX9uqLJJX3jDMTwzkNA"), "Public/Gs7xQVtzpgkbGRAxFatQKH8AHJX9uqLJJX3jDMTwzkNA");
  check("recipientReviewLabel name", L.recipientReviewLabel("jef"), "jef");
  check("FIRST_RECEIVE_KEY_NOTE uses initial key wording", [
    L.FIRST_RECEIVE_KEY_NOTE.includes("initial key"),
    L.FIRST_RECEIVE_KEY_NOTE.includes("lezpay:"),
  ], [true, false]);

  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const logicSrc = readFileSync(new URL("./qml/logic.mjs", import.meta.url), "utf8");
  const meta = JSON.parse(readFileSync(new URL("./metadata.json", import.meta.url), "utf8"));
  check("metadata.json version 0.26.15 (module 0.26.13)", [meta.version, meta.dependencies[0].version], ["0.26.15", ">=0.26.13"]);
  check("Main.qml stops calling it payment address (lezpay:...)", [
    qml.includes("payment address (lezpay:"),
    qml.includes("Your payment address"),
    qml.includes("Copy payment address"),
    qml.includes("sendTo.focusInput()"),
    qml.includes('root.copy(root.walletReceive.publicKey, "Initial key")'),
  ], [false, false, false, true, true]);
  check("No BigInt in logic.mjs or Main.qml", [
    /\bBigInt\b/.test(logicSrc),
    /\bBigInt\b/.test(qml),
  ], [false, false]);
}

// 0.23: generic `calls` batch and `set_text` approval sheets (ChunkTech & Vesting decoupled).
{
  const L = await import("./qml/logic.mjs");
  const acct = "Public/G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE";
  const choices = [{ account: acct, account_kind: "public", pays: true, granted: true }];

  const callsReq = {
    id: "r-calls-1",
    kind: "calls",
    app: "chunktech",
    count: 16,
    summary: "Store cat.png (15 pieces + manifest)",
    fee_note: "about 44,800,000 LEZ",
    account: acct,
    choices,
  };
  check("preTicked pre-ticks paying account for calls", L.preTicked(callsReq, false), [acct]);
  check("canApprove allows calls with paying account", L.canApprove({ request: callsReq, busy: false, chosen: [acct], risky: false, understood: false }), true);

  const setTextReq = {
    id: "r-text-1",
    kind: "set_text",
    app: "chunktech",
    name: "mycat",
    display: "mycat.lez",
    key: "cid",
    value: "zz3MgqSM51VEAxNp",
    action: "register_and_set",
    account: acct,
    choices,
  };
  check("preTicked pre-ticks paying account for set_text", L.preTicked(setTextReq, false), [acct]);
  check("canApprove allows set_text with paying account", L.canApprove({ request: setTextReq, busy: false, chosen: [acct], risky: false, understood: false }), true);

  const now = 1792000000000;
  check("activityLine app_calls", L.activityLine({ kind: "app_calls", chain: "lez", zone: "lez-0.4.1", count: 16, app: "chunktech", state: "done", at: now }, now).title, "Program batch for chunktech");
  check("activityLine set_text", L.activityLine({ kind: "set_text", chain: "lez", name: "mycat", key: "cid", action: "register_and_set", app: "chunktech", state: "done", at: now }, now).title, "Updated mycat");

  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml 0.23 generic calls & set_text sheets; no ChunkTech or Vesting app code", [
    qml.includes('sheetBody.kind === "calls"'),
    qml.includes('sheetBody.kind === "set_text"'),
    qml.includes('"Approve and send all"'),
    qml.includes('"Register and update"'),
    qml.includes('sheetBody.kind === "store_file"'),
    qml.includes('sheetBody.kind === "store_folder"'),
    qml.includes('sheetBody.kind === "point_name"'),
    qml.includes("chunkProgressTimer"),
    qml.includes('import "vesting.mjs"'),
    qml.includes('id: vestFlick'),
    qml.includes('readonly property string neededModule: "0.26.13"'),
    qml.includes('readonly property string appVersion: "0.26.15"'),
    !qml.includes("!value.cli && cliPath === \"\" && !toolAutoTried"),
  ], [true, true, true, true, false, false, false, false, false, false, true, true, true]);
}

// Names Messages v1: pure helpers + removal of chat_module from Main.qml.
{
  const L = await import("./qml/logic.mjs");
  const addrA = "a1b2c3d4" + "00".repeat(24) + "e5f6a7b8";
  const addrB = "11223344" + "99".repeat(24) + "55667788";

  check("msgNetworkState maps online/offline/connecting and never unknown", [
    L.msgNetworkState({ state: "online" }),
    L.msgNetworkState({ state: "offline" }),
    L.msgNetworkState({ state: "connecting" }),
    L.msgNetworkState({ state: "unknown" }),
    L.msgNetworkState(null),
  ], [
    { state: "online", label: "Online", kind: "ok" },
    { state: "offline", label: "Offline", kind: "problem" },
    { state: "connecting", label: "Connecting…", kind: "busy" },
    { state: "connecting", label: "Connecting…", kind: "busy" },
    { state: "connecting", label: "Connecting…", kind: "busy" },
  ]);

  check("msgShortAddress & msgShareAddress", [
    L.msgShortAddress(addrA),
    L.msgShortAddress("msg:" + addrA.toUpperCase()),
    L.msgShortAddress("k:" + addrA),
    L.msgShareAddress(addrA),
    L.msgShareAddress("MSG:" + addrA.toUpperCase()),
    L.msgShareAddress("not-a-key"),
  ], [
    "a1b2c3d4…e5f6a7b8",
    "a1b2c3d4…e5f6a7b8",
    "a1b2c3d4…e5f6a7b8",
    "msg:" + addrA,
    "msg:" + addrA,
    "",
  ]);

  check("msgHeaderSummary states", [
    L.msgHeaderSummary(null, "").title,
    L.msgHeaderSummary({ main_name: "alice", turned_on: false, main_checking: false }, "alice").title,
    L.msgHeaderSummary({ main_name: "alice", turned_on: false, main_checking: true }, "alice").title,
    L.msgHeaderSummary({ main_name: "alice", turned_on: true }, "alice").title,
    L.msgHeaderSummary({ main_name: "alice", turned_on: true }, "alice").turnedOn,
  ], [
    "No name on this computer yet",
    "Messages for alice: Off",
    "Messages for alice: Checking…",
    "Messages for alice: On",
    true,
  ]);

  check("msgConvoTitle & msgConvoTarget", [
    L.msgConvoTitle({ id: "d:alice", peer_name: "alice", peer_address: addrA }),
    L.msgConvoTarget({ id: "d:alice", peer_name: "alice", peer_address: addrA }),
    L.msgConvoTitle({ id: "k:" + addrB, peer_name: null, peer_address: addrB }),
    L.msgConvoTarget({ id: "k:" + addrB, peer_name: null, peer_address: addrB }),
  ], [
    "alice",
    "alice",
    "11223344…55667788",
    "msg:" + addrB,
  ]);

  check("msgStateInfo outgoing and incoming", [
    L.msgStateInfo({ direction: "out", state: "waiting" }),
    L.msgStateInfo({ direction: "out", state: "sent" }),
    L.msgStateInfo({ direction: "out", state: "failed", error: "no peers\u202e" }),
    L.msgStateInfo({ direction: "in", verified: true }),
    L.msgStateInfo({ direction: "in", verified: false }),
  ], [
    { mark: "◷", label: "Sending…", failed: false, waiting: true, unverified: false, reason: "" },
    { mark: "✓", label: "Sent", failed: false, waiting: false, unverified: false, reason: "" },
    { mark: "!", label: "Not sent", failed: true, waiting: false, unverified: false, reason: "no peers" },
    { mark: "", label: "", failed: false, waiting: false, unverified: false, reason: "" },
    { mark: "Not verified", label: "Not verified", failed: false, waiting: false, unverified: true, reason: "" },
  ]);

  check("msgAddressChangedText & msgBodyText", [
    L.msgAddressChangedText({ peer_name: "alice", address_changed: false }),
    L.msgAddressChangedText({ peer_name: "alice", address_changed: true, changed_to: addrB }),
    L.msgBodyText("line 1\nline 2\u202e\u0007"),
  ], [
    "",
    "alice's messaging address changed to 11223344…55667788. Sending is paused until you accept the new address.",
    "line 1\nline 2",
  ]);

  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const modMeta = JSON.parse(readFileSync(new URL("../basecamp-module/metadata.json", import.meta.url), "utf8"));
  const appMeta = JSON.parse(readFileSync(new URL("./metadata.json", import.meta.url), "utf8"));
  // The module calls delivery_module by name (the builder refuses a declared dependency with no LIDL contract);
  // the Names app declares it, so Basecamp starts delivery_module when Names opens.
  check("the Names app depends on delivery_module; the module declares none", [
    modMeta.version,
    Array.isArray(modMeta.dependencies) && modMeta.dependencies.length === 0,
    (appMeta.dependencies || []).some(d => d.name === "delivery_module"),
  ], ["0.26.13", true, true]);

  check("Main.qml removes chat_module completely", [
    qml.includes("chat_module"),
    qml.includes("chatAsk"),
    qml.includes("chatLoad"),
    qml.includes("chatPublish"),
    qml.includes("noteChatAddress"),
    qml.includes("New group"),
    qml.includes("Open Chat"),
    qml.includes("Messaging is starting up"),
    qml.includes("chatNewGroup"),
  ], [false, false, false, false, false, false, false, false, false]);

  check("Main.qml wires Names Messages v1 methods and UI", [
    qml.includes('askLater("msg_status"'),
    qml.includes('askLater("msg_turn_on"'),
    qml.includes('askLater("msg_start"'),
    qml.includes('askLater("msg_conversations"'),
    qml.includes('askLater("msg_read"'),
    qml.includes('askLater("msg_send"'),
    qml.includes('askLater("msg_retry"'),
    qml.includes('askLater("msg_accept_address"'),
    qml.includes('askLater("msg_mark_read"'),
    qml.includes("Turn on messages"),
    qml.includes("Your messaging address:"),
    qml.includes("Accept new address"),
    qml.includes("Not verified"),
    qml.includes("Logic.msgNetworkState("),
    qml.includes("Logic.msgHeaderSummary("),
  ], [true, true, true, true, true, true, true, true, true, true, true, true, true, true, true]);
  // Selecting across bubbles, and the size of the words.
  const talk = [{ id: "1", text: "hello there" }, { id: "2", text: "" }, { id: "3", text: "two\nlines" }, { id: "4", text: "bye" }];
  const over = L.msgSelRange(talk, { id: "1", pos: 6 }, { id: "4", pos: 2 });
  check("a selection over several messages copies each on its own line", L.msgSelText(talk, over), "there\ntwo\nlines\nby");
  check("dragged upwards it is the same selection", L.msgSelRange(talk, { id: "4", pos: 2 }, { id: "1", pos: 6 }), over);
  check("a message arriving before it moves nothing", L.msgSelText([{ id: "0", text: "new" }, ...talk], L.msgSelRange([{ id: "0", text: "new" }, ...talk], { id: "1", pos: 6 }, { id: "4", pos: 2 })), "there\ntwo\nlines\nby");
  check("part of one message, a plain click, a message gone, nothing", [
    L.msgSelText(talk, L.msgSelRange(talk, { id: "1", pos: 5 }, { id: "1", pos: 0 })),
    L.msgSelRange(talk, { id: "1", pos: 5 }, { id: "1", pos: 5 }),
    L.msgSelRange(talk, { id: "9", pos: 5 }, { id: "1", pos: 5 }),
    L.msgSelText(talk, null),
  ], ["hello", null, null, ""]);
  check("a double click takes the word", [L.msgWordAt("hello there", 7), L.msgWordAt("hello", 0), L.msgWordAt("", 0)], [[6, 11], [0, 5], [0, 0]]);
  check("text sizes step, stop at the ends, and a bad kept one is 1", [
    L.msgScaleStep(1, 1), L.msgScaleStep(1, -1), L.msgScaleStep(2, 1), L.msgScaleStep(0.85, -1), L.msgScaleRead("1.3"), L.msgScaleRead("77"), L.msgScaleRead(undefined),
  ], [1.15, 0.85, 2, 0.85, 1.3, 1, 1]);
  check("a conversation's title never shows its internal id", [
    L.msgConvoTitle({ id: "d:android", peer_name: null }),
    L.msgConvoTitle({ id: "d:android", peer_name: "android" }),
  ], ["android", "android"]);

  check("a conversation without peer_name still has a send target", [
    L.msgConvoTarget({ id: "d:android", peer_name: null }),
    L.msgConvoTarget({ id: "d:android", peer_name: "android" }),
  ], ["android", "android"]);
}

// 0.19.19: main-name ownership rules (not held -> cleared, fallback never used, other-wallet names filtered)
// and failed/stuck pending registration one-line collapse with Retry + Dismiss.
{
  const L = await import("./qml/logic.mjs");

  // 1. Main-name rules: only a name currently held by THIS wallet is accepted; never falls back.
  const heldEntries = [
    { name: "e2e1204", state: "held until 2027-01-01", lapsed: false },
    { name: "alice", state: "held until 2027-01-01", lapsed: false },
  ];
  check("resolveMainName accepts held name", L.resolveMainName("e2e1204", heldEntries, { known: true }), {
    mainName: "e2e1204",
    clearedMainName: "",
    notice: "",
    heldNames: ["e2e1204", "alice"],
  });

  // Saved main name not held (transferred away or held by another wallet): cleared + exact plain line, no fallback.
  check("resolveMainName clears unheld name and never falls back", L.resolveMainName("jefmacbook", heldEntries, { known: true }), {
    mainName: "",
    clearedMainName: "jefmacbook",
    notice: "jefmacbook is no longer held by this wallet — choose a main name",
    heldNames: ["e2e1204", "alice"],
  });

  // Lapsed saved main name: cleared + exact plain line, no fallback.
  const withLapsed = [
    { name: "jefmacbook", state: "lapsed until 2026-12-01", lapsed: true },
    { name: "e2e1204", state: "held until 2027-01-01", lapsed: false },
  ];
  check("resolveMainName clears lapsed main name", L.resolveMainName("jefmacbook", withLapsed, { known: true }), {
    mainName: "",
    clearedMainName: "jefmacbook",
    notice: "jefmacbook is no longer held by this wallet — choose a main name",
    heldNames: ["e2e1204"],
  });

  // Empty saved main name never falls back to another held name.
  check("resolveMainName never auto-picks a fallback when empty", L.resolveMainName("", heldEntries, { known: true }), {
    mainName: "",
    clearedMainName: "",
    notice: "",
    heldNames: ["e2e1204", "alice"],
  });

  // Module-reported cleared main name still surfaces the plain line when savedMain is already empty.
  check("resolveMainName shows clearedMainName notice from module", L.resolveMainName("", heldEntries, { known: true, clearedMainName: "jefmacbook" }), {
    mainName: "",
    clearedMainName: "jefmacbook",
    notice: "jefmacbook is no longer held by this wallet — choose a main name",
    heldNames: ["e2e1204", "alice"],
  });

  // 2. Turn on messages acts strictly on the exact card name; refuses unheld or empty with plain reason.
  check("msgTurnOnCheck acts on exact held card name and refuses unheld/empty", [
    L.msgTurnOnCheck("e2e1204", heldEntries),
    L.msgTurnOnCheck("jefmacbook", heldEntries),
    L.msgTurnOnCheck("", heldEntries),
  ], [
    { ok: true, name: "e2e1204", reason: "" },
    { ok: false, name: "jefmacbook", reason: "jefmacbook is not held by this wallet." },
    { ok: false, name: "", reason: "Choose a main name this wallet holds first." },
  ]);

  // msgHeaderSummary with heldNames refuses unheld card name instead of falling back.
  const unheldHdr = L.msgHeaderSummary({ turned_on: false }, "jefmacbook", heldEntries);
  check("msgHeaderSummary refuses unheld card name with no fallback", [
    unheldHdr.name,
    unheldHdr.canTurnOn,
    unheldHdr.turnedOn,
    unheldHdr.whyDisabled,
    unheldHdr.clearedNotice,
  ], [
    "jefmacbook",
    false,
    false,
    "jefmacbook is not held by this wallet.",
    "jefmacbook is no longer held by this wallet — choose a main name",
  ]);

  // On load, and while the list or the chain read is behind: a calm "Checking…", no button, nothing red.
  for (const [what, st, held] of [
    ["before the first status", null, null],
    ["the module checks the chain", { main_name: "jefmacbook", main_checking: true }, null],
    ["the module checks, the list lacks it", { main_name: "jefmacbook", main_checking: true }, heldEntries],
    ["the module holds it, the list is behind", { main_name: "jefmacbook", turned_on: false }, []],
  ]) {
    const h = L.msgHeaderSummary(st, "jefmacbook", held);
    check("msgHeaderSummary calm: " + what, [h.title, h.checking, h.canTurnOn, h.buttonLabel, h.whyDisabled, h.clearedNotice],
      ["Messages for jefmacbook: Checking…", true, false, "", "", ""]);
  }
  check("msgHeaderSummary: on, though the list is behind", L.msgHeaderSummary({ main_name: "jefmacbook", turned_on: true }, "", []).turnedOn, true);
  check("another network is said", [
    L.msgNetworkState({ state: "other_network" }).label,
    L.msgOfflineLine({ state: "other_network" }).startsWith("Another app started Basecamp's messaging on a different network"),
  ], ["Other network", true]);

  // 0.26.13: a wallet that holds a name is never told it has none, nor is one whose names aren't read yet.
  const noMain = (held) => L.msgHeaderSummary({ main_name: null, turned_on: false }, "", held, { base_fee_exec: "8" });
  check("Messages: a held name that isn't main is offered, with its fee", [noMain([{ name: "satoshi" }]).title, /You hold satoshi.*may cost about 416,000/.test(noMain([{ name: "satoshi" }]).subtitle), /You hold 2 names/.test(noMain([{ name: "satoshi" }, { name: "lily" }]).subtitle), noMain([{ name: "satoshi" }]).buttonLabel], ["Choose your main name", true, true, ""]);
  check("Messages: names not read yet are looked for, and nobody is sent to get one", [noMain(null).title, noMain(null).buttonLabel, noMain(null).whyDisabled], ["Looking for your names…", "", ""]);
  check("Messages: no name here says what to do with one you have", [noMain([]).title, /Already have a name\? Add it under Names, don't register it again/.test(noMain([]).subtitle), noMain([]).buttonLabel], ["No name on this computer yet", true, "Go to Names"]);
  const line = (main, o) => L.ownNameLine(main, { welcome: false, saved: "", held: 0, known: true, registry: true, ...o });
  check("side bar: the name line", [line("satoshi", {}), line("", { welcome: true }), line("", { saved: "lily", known: false }), line("", { held: 1 }), line("", { held: 1, known: false }), line("", { known: false }), line("", {})],
    ["satoshi", "Welcome", "lily", "No main name yet", "No main name yet", "Looking for your names…", "No name on this computer yet"]);

  check("kept tick: read back, junk dropped", [L.msgWantedRead('["alice","alice","BAD name",3]'), L.msgWantedRead("{"), L.msgWantedRead("")], [["alice"], [], []]);
  const off = { main_name: null, turned_on: false };
  check("kept tick: offered only for a held name, not one this window registers, nor one that is on", [
    L.msgWantedOffer(["bob", "satoshi"], [{ name: "satoshi" }], {}, off), L.msgWantedOffer(["satoshi"], [{ name: "satoshi" }], { satoshi: true }, off),
    L.msgWantedOffer(["satoshi"], [{ name: "satoshi" }], {}, { main_name: "satoshi", turned_on: true }), L.msgWantedOffer(["satoshi"], [{ name: "satoshi" }], {}, null)], ["satoshi", "", "", ""]);
  check("kept tick: says what it does and costs", [/also makes it your main name\. Each of the two changes may cost about 416,000 LEZ, about 832,000 LEZ together\.$/.test(L.msgWantedLine("satoshi", false, { base_fee_exec: "8" })), /main name/.test(L.msgWantedLine("satoshi", true, null))], [true, false]);
  const added = (line) => L.addNameAnswer({ name: "jef04", notYours: true, line });
  check("Add: free, or somebody else's", [/isn't registered to anyone.*register it/.test(added("Error: jef04 is not registered")), /^No account in this wallet holds jef04/.test(added("this wallet doesn't hold jef04, so it isn't added.")), /register it/.test(added("this wallet doesn't hold jef04, so it isn't added."))], [true, true, false]);

  const clearedHdr = L.msgHeaderSummary({ main_name: null, cleared_main_name: "jefmacbook", turned_on: false }, "", heldEntries);
  check("msgHeaderSummary shows cleared notice when module cleared main name", [
    clearedHdr.hasName,
    clearedHdr.clearedMainName,
    clearedHdr.clearedNotice,
  ], [
    false,
    "jefmacbook",
    "jefmacbook is no longer held by this wallet — choose a main name",
  ]);

  // 3. Other-wallet / non-held names are filtered out of this wallet's lists (Contacts/conversations stay separate).
  const mixedCli = [
    { name: "e2e1204", state: "held until 2027-01-01", lapsed: false },
    { name: "otherone", state: "held by another wallet", lapsed: false },
    { name: "goneone", state: "no longer held by this wallet", lapsed: false },
    { name: "flagother", other_wallet: true },
    { name: "flagunheld", held: false },
    { name: "roykeane", failed: true, state: "NOT registered: not enough funds" },
    { name: "inprog", registering: true, state: "registering, about 5 minutes" },
    { name: "lapsedone", state: "lapsed until 2026-12-01", lapsed: true },
    { name: "anon-fox", state: "held until 2027-01-01", lapsed: false },
  ];
  check("walletOwnNames filters other-wallet and pending/failed entries", L.walletOwnNames([], mixedCli).map((e) => e.name), [
    "e2e1204",
    "lapsedone",
    "anon-fox",
  ]);
  check("heldWalletNames excludes lapsed and anon too", L.heldWalletNames([], mixedCli, { excludeAnon: "anon-fox" }).map((e) => e.name), [
    "e2e1204",
  ]);

  // 4. Failed or stuck registrations collapse to ONE line with Retry (when resumable) and Dismiss;
  //    entries still in progress keep their progress line.
  const failedFunds = L.pendingRowSummary({ name: "roykeane", failed: true, state: "NOT registered: holds 500,000; takes 1,500,000" });
  check("pendingRowSummary collapses failed funds entry to one line with Retry + Dismiss", [
    failedFunds.failed,
    failedFunds.inProgress,
    failedFunds.line,
    failedFunds.canRetry,
    failedFunds.canDismiss,
  ], [
    true,
    false,
    "roykeane — registration didn't finish (not enough funds — needs 1,000,000 more)",
    true,
    true,
  ]);

  const failedTaken = L.pendingRowSummary({ name: "roykeane", failed: true, problem: "already registered" });
  check("pendingRowSummary disables Retry when already registered", [
    failedTaken.line,
    failedTaken.canRetry,
    failedTaken.canDismiss,
  ], [
    "roykeane — registration didn't finish (already registered to someone else)",
    false,
    true,
  ]);

  const failedExpired = L.pendingRowSummary(
    { name: "roykeane", stage: "committed", reveal_by: 1000 },
    { nowMs: 2000 }
  );
  check("pendingRowSummary collapses expired commitment with Retry disabled", [
    failedExpired.line,
    failedExpired.canRetry,
    failedExpired.canDismiss,
  ], [
    "roykeane — registration didn't finish (24-hour window expired)",
    false,
    true,
  ]);

  const failedRefused = L.pendingRowSummary(
    { name: "roykeane", stage: "committed", owner: "CCVd" },
    { refused: true, result: { kind: "problem", text: "could not reach the sequencer" } }
  );
  check("pendingRowSummary collapses refused pendingNames entry with Retry + Dismiss", [
    failedRefused.line,
    failedRefused.canRetry,
    failedRefused.canDismiss,
  ], [
    "roykeane — registration didn't finish (couldn't reach the network)",
    true,
    true,
  ]);

  const cliInProgress = L.pendingRowSummary({ name: "freshname", registering: true, state: "registering, about 4 minutes" });
  check("pendingRowSummary keeps progress line for in-progress CLI registration", [
    cliInProgress.failed,
    cliInProgress.inProgress,
    cliInProgress.line,
    cliInProgress.canRetry,
    cliInProgress.canDismiss,
  ], [
    false,
    true,
    "Step 2 of 3 · waiting 4 min, then about 4",
    false,
    false,
  ]);

  const pubInProgress = L.pendingRowSummary(
    { name: "pubname", stage: "committed", ready_at: 1792000000000 },
    { clock: () => "12:05" }
  );
  check("pendingRowSummary keeps progress line for in-progress public registration", [
    pubInProgress.failed,
    pubInProgress.inProgress,
    pubInProgress.line,
    pubInProgress.canDismiss,
  ], [
    false,
    true,
    "Step 1 of 2 sent. Finishing at 12:05. Keep Names open.",
    false,
  ]);

  // 5. Static checks on Main.qml and logic.mjs for 0.19.19 rules.
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const logicSrc = readFileSync(new URL("./qml/logic.mjs", import.meta.url), "utf8");
  check("Main.qml & logic.mjs 0.19.19 static checks", [
    qml.includes("Logic.resolveMainName("),
    qml.includes("Logic.walletOwnNames("),
    qml.includes("Logic.heldWalletNames("),
    qml.includes("Logic.msgTurnOnCheck("),
    qml.includes("Logic.pendingRowSummary("),
    qml.includes('askLater("pending_dismiss"'),
    qml.includes("root.msgTurnOn(messagesScreen.hdr.name)"),
    qml.includes("var name = msgStatus && msgStatus.main_name ? String(msgStatus.main_name) : mainName"),
    /\bBigInt\b|\b0n\b/.test(logicSrc),
    /\bBigInt\b|\b0n\b/.test(qml),
  ], [true, true, true, true, true, true, true, false, false, false]);
}

// 0.19.23 (Basecamp 0.4.1): nothing in Names calls package_manager or package_downloader;
// installs hand off through the app-to-app `apps.install` intent.
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const logicSrc = readFileSync(new URL("./qml/logic.mjs", import.meta.url), "utf8");
  const metaSrc = readFileSync(new URL("./metadata.json", import.meta.url), "utf8");
  const meta = JSON.parse(metaSrc);
  const uses = (meta.uses || []).map((u) => u.intent);
  check("no package_manager, package_downloader or confirm_install in QML/JS/metadata", [
    /package_manager|package_downloader|confirm_install/.test(qml),
    /package_manager|package_downloader|confirm_install/.test(logicSrc),
    /package_manager|package_downloader|confirm_install/.test(metaSrc),
  ], [false, false, false]);
  check("metadata.json uses apps.install instead of basecamp.packages.confirm_install", [
    uses.includes("apps.install"),
    uses.includes("basecamp.packages.confirm_install"),
  ], [true, false]);
  check("Main.qml installs LEZ Bridge through apps.install and drops loadInstalled/installedList", [
    qml.includes('logos.request("apps.install", { name: "lez_bridge" }'),
    qml.includes("loadInstalled"),
    qml.includes("installedList"),
    qml.includes('enabledNow: setupBox.setup.action !== "" && setupBox.setup.state !== "busy"'),
  ], [true, false, false, true]);
  check("setupKind: manual and reopen are plain lines, never red problems", [
    L.setupKind("manual"),
    L.setupKind("reopen"),
    L.setupKind("install"),
    L.setupKind("update"),
  ], ["", "", "", ""]);
}

// 0.20.0: private claims on LEZ 0.4.1 (public signer + on-demand proving tool download).
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");

  check("FULL_TOOL_DOWNLOAD enabled for LEZ 0.4.1 proving tool", L.FULL_TOOL_DOWNLOAD, true);
  check("PROVER_DOWNLOAD_REASON is plain one-line text", [
    L.PROVER_DOWNLOAD_REASON.includes("Private claims are proven on this computer"),
    L.PROVER_DOWNLOAD_REASON.includes("a one-time download that other Logos apps share"),
    L.PROVER_DOWNLOAD_REASON.includes("RISC Zero's prover"),
  ], [true, true, true]);

  check("privateCallSignerLabel: the signer pays only when the simulation found it does", [
    L.privateCallSignerLabel({ signer: "Public/S", sheet: { fee_payer: "Public/S" } }),
    L.privateCallSignerLabel({ signer: "Public/S", sheet: { fee_payer: "Private/A" } }),
    L.privateCallSignerLabel({ signer: "Public/S", sheet: { fee_payer: null } }),
    L.privateCallSignerLabel({ signer: "Public/S" }),
    L.privateCallSignerLabel(null),
  ], ["Signs and pays the fee", "Signs", "Signs", "Signs", "Signs"]);
  check("privateCallAccountLabel switches to Receives into when signer is set", [
    L.privateCallAccountLabel({ kind: "private_call", account: "Private/A" }),
    L.privateCallAccountLabel({ kind: "private_call", account: "Private/A", signer: "Public/S" }),
    L.privateCallAccountLabel(null),
  ], ["From", "Receives into", "From"]);

  check("privateCallNeedsProver detects needs_prover and downloading_prover only", [
    L.privateCallNeedsProver({ kind: "private_call", check: "needs_prover" }),
    L.privateCallNeedsProver({ kind: "private_call", check: "downloading_prover" }),
    L.privateCallNeedsProver({ kind: "private_call", check: "checking" }),
    L.privateCallNeedsProver({ kind: "private_call", check: "ready" }),
    L.privateCallNeedsProver({ kind: "call", check: "needs_prover" }),
  ], [true, true, false, false, false]);

  check("proverInstallLine prefers live progress then log tail", [
    L.proverInstallLine("", "Downloading the proving tool: 34 of 101 MB"),
    L.proverInstallLine("old\nDownloading the proving tool: 12 of 101 MB\n", ""),
    L.proverInstallLine("Verifying the proving tool…\n", ""),
    L.proverInstallLine("other line", ""),
  ], [
    "Downloading the proving tool: 34 of 101 MB",
    "Downloading the proving tool: 12 of 101 MB",
    "Verifying the proving tool…",
    "",
  ]);

  const baseReq = {
    kind: "private_call",
    account: "Private/A",
    signer: "Public/S",
    choices: [{ account: "Private/A" }],
  };
  check("canApprove blocks needs_prover and downloading_prover", [
    L.canApprove({ request: Object.assign({}, baseReq, { check: "needs_prover" }), busy: false, chosen: ["Private/A"] }),
    L.canApprove({ request: Object.assign({}, baseReq, { check: "downloading_prover" }), busy: false, chosen: ["Private/A"] }),
    L.canApprove({ request: Object.assign({}, baseReq, { check: "ready", sheet: { refused: false } }), busy: false, chosen: ["Private/A"] }),
  ], [false, false, true]);

  check("approveWhy explains prover download states plainly", [
    L.approveWhy({ request: Object.assign({}, baseReq, { check: "needs_prover" }), busy: false, chosen: ["Private/A"] }),
    L.approveWhy({ request: Object.assign({}, baseReq, { check: "downloading_prover" }), busy: false, chosen: ["Private/A"] }),
  ], [
    "Download the proving tool above first, or press Decline.",
    "Waiting for the proving tool download to finish.",
  ]);

  check("Main.qml private_call sheet supports public signer and proving tool download", [
    qml.includes('label: Logic.privateCallSignerLabel(sheetBody.request)'),
    qml.includes("Logic.privateCallAccountLabel(sheetBody.request)"),
    qml.includes("Logic.privateCallNeedsProver(sheetBody.request)"),
    qml.includes("Logic.proverInstallLine("),
    qml.includes('"Download proving tool (about " + root.proverToolInfo.approx_mb + " MB)"'),
    qml.includes('Logic.privateCallNeedsProver(sheetBody.request) ? "Decline" : "Reject"'),
  ], [true, true, true, true, true, true]);

  // SDK 1.1.0 wrapper checks (NamesWalletSDK.mjs + NamesWallet.qml).
  const SDK = await import("../sdk/qml/NamesWalletSDK.mjs");
  const sdkQml = readFileSync(new URL("../sdk/qml/NamesWallet.qml", import.meta.url), "utf8");
  check("NamesWalletSDK 1.1.0 version & compatibility", [
    SDK.VERSION,
    SDK.SDK_VERSION,
    SDK.speaks("1.1"),
    SDK.speaks("1.0"),
    SDK.speaks("2.0"),
    sdkQml.includes("function proposePrivateCall(account, call, summary, handlers, options)"),
  ], ["1.1.0", "1.1", true, true, false, true]);

  check("NamesWalletSDK requestLine handles prover download and private proving states", [
    SDK.requestLine({ state: "pending", check: "needs_prover" }, "the claim"),
    SDK.requestLine({ state: "pending", check: "downloading_prover" }, "the claim"),
    SDK.requestLine({ state: "running", kind: "private_call" }, "the claim"),
    SDK.requestLine({ state: "rejected", error: "You declined downloading the proving tool. Nothing was sent." }, "the claim"),
  ], [
    "Waiting for you to download the proving tool in Names Wallet.",
    "Names Wallet is downloading the proving tool…",
    "Names Wallet is proving and sending the claim…",
    "You declined downloading the proving tool. Nothing was sent.",
  ]);

  let sentCall = null;
  let updates = [];
  let finished = null;
  let pollCount = 0;
  const fakeWallet = SDK.create({
    call: function(_module, method, args, cb) {
      if (method === "propose_private_call") {
        sentCall = { method, args };
        cb(JSON.stringify({ success: true, value: { request: "req-1", state: "pending", check: "needs_prover" } }));
        return true;
      }
      if (method === "request_status") {
        pollCount++;
        if (pollCount === 1) {
          cb(JSON.stringify({ success: true, value: { request: "req-1", state: "pending", check: "ready", quote: { fee_about: "100", covered: true } } }));
        } else {
          cb(JSON.stringify({ success: true, value: { request: "req-1", state: "done", tx: "txhash1" } }));
        }
        return true;
      }
      return false;
    },
    later: function(f) { f(); },
  });
  fakeWallet.proposePrivateCall("Private/AAA", { programs: ["P"], signer: "Public/SSS", accounts: [], instruction_hex: "aa" }, "Claim", {
    update: function(r) { updates.push(r); },
    done: function(r) { finished = r; },
  }, { open: false });
  check("NamesWalletSDK proposePrivateCall sends JSON and streams quote updates", [
    sentCall.method,
    sentCall.args[0],
    JSON.parse(sentCall.args[1]).signer,
    sentCall.args[2],
    updates.length,
    updates[0].quote.covered,
    finished.tx,
  ], ["propose_private_call", "Private/AAA", "Public/SSS", "Claim", 1, true, "txhash1"]);

  // 0.20.1 fixes: P1 (sent state), P6 (public call fee), P7 (header balance), P8 (private proving banner), P18 (Fact label wrap).
  check("P1: answerOutcome and SDK treat sent as waiting for block", [
    L.answerOutcome({ state: "sent", kind: "call", tx: "0123456789abcdef0123456789abcdef" }, true, "Vest"),
    L.answerOutcome({ state: "sent", kind: "call", tx: "" }, true, "Vest"),
    SDK.requestOpen({ state: "sent", tx: "abc" }),
    SDK.requestLine({ state: "sent", tx: "abc" }, "the call"),
  ], [
    { settled: true, back: true, tone: "waiting", notice: "Sent for Vest (012345…cdef); waiting for its block…" },
    { settled: true, back: true, tone: "waiting", notice: "Sent for Vest; waiting for its block…" },
    true,
    "Sent · transaction abc; waiting for its block…",
  ]);

  check("P6: callFeeEstimate quotes public call fees from module or cli_fee quote", [
    L.callFeeEstimate(null, 200, { about: "1209600", at_most: "2035800" }),
    L.callFeeEstimate({ base_fee_exec: 8, base_fee_stor: 8, next_base_fee_exec_ceiling: 9, next_base_fee_stor_ceiling: 9 }, 200, null),
    L.callFeeEstimate({ base_fee_exec: 8, base_fee_stor: 8 }, 200, null),
    L.callFeeEstimate(null, 200, null),
    qml.includes('if (request.kind === "transfer" || request.kind === "call")'),
    qml.includes("Logic.callFeeEstimate(root.feeQuote, sheetBody.request.instruction_len, Logic.feeForChosen(sheetBody.request, root.appChosen))"),
  ], [
    "about 1,209,600, at most 2,035,800 LEZ (sized when it's tried, just before sending; if the call would fail, nothing is sent)",
    "about 1,209,600, at most 2,035,800 LEZ (sized when it's tried, just before sending; if the call would fail, nothing is sent)",
    "about 1,209,600, at most 2,035,800 LEZ (sized when it's tried, just before sending; if the call would fail, nothing is sent)",
    "",
    true,
    true,
  ]);

  const bn = { read: { accounts: [{ account: "Public/AAA", found: true, native: "978379592" }] } };
  check("P7: walletHeaderBalance reads bridgeNet on LEZ 0.4 (null while unread, never cliBalance) and cliBalance on LEZ 0.3", [
    L.walletHeaderBalance("0.4", "Public/AAA", bn, { public: { balance: "994382752" } }, []),
    L.walletHeaderBalance("0.4", "Public/AAA", null, { public: { balance: "994382752" } }, []),
    L.walletHeaderBalance("0.3", "Public/AAA", bn, { public: { balance: "994382752" } }, []),
    L.walletHeaderBalance("0.4", "Public/BBB", bn, null, [{ account: "Public/BBB", balance: "500" }]),
    L.walletHeaderBalance("0.3", "Public/BBB", bn, null, [{ account: "Public/BBB", balance: "500" }]),
    qml.includes("Logic.walletHeaderBalance(walletNet, walletAddress, bridgeNet, cliBalance, cliAccounts)"),
    qml.includes("function refreshAppBalances()"),
  ], ["978379592", null, "994382752", null, "500", true, true]);

  const activePriv = { id: "r1", kind: "private_call", app: "Vest" };
  check("P8: activeAppRequestUpdate updates phases and clears/replaces notice when done", [
    L.activeAppRequestUpdate({ state: "running", phase: "prove" }, activePriv),
    L.activeAppRequestUpdate({ state: "running", phase: "submit" }, activePriv),
    L.activeAppRequestUpdate({ state: "running", phase: "confirm", tx: "0123456789abcdef0123" }, activePriv),
    L.activeAppRequestUpdate({ state: "done", tx: "0123456789abcdef0123" }, activePriv),
    L.activeAppRequestUpdate({ state: "failed", problem: "reverted on chain" }, activePriv),
    L.activeAppRequestUpdate({ state: "cancelled" }, activePriv),
    qml.includes("id: appActiveTimer"),
    qml.includes("Logic.activeAppRequestUpdate(outcome, active)"),
  ], [
    { done: false, refresh: false, notice: "", tone: "waiting" },
    { done: false, refresh: false, notice: "Submitting for Vest…", tone: "waiting" },
    { done: false, refresh: false, notice: "Sent for Vest (012345…0123); waiting for its block…", tone: "waiting" },
    { done: true, refresh: true, notice: "Done for Vest · 012345…0123.", tone: false },
    { done: true, refresh: true, notice: "Couldn't finish for Vest: reverted on chain", tone: true },
    { done: true, refresh: false, notice: "", tone: false },
    true,
    true,
  ]);

  check("P18: Fact labels wrap cleanly and privateCallBox widens label column", [
    qml.includes("property int labelWidth: 120"),
    // 0.21.6: the label column holds unless the page is narrow, then the label sits above.
    qml.includes("Layout.maximumWidth: fact.stacked ? 100000 : fact.labelWidth"),
    qml.includes("wrapMode: Text.WordWrap"),
    qml.includes('label: Logic.privateCallSignerLabel(sheetBody.request)\n                labelWidth: root.sheetLabel'),
  ], [true, true, true, true]);
  // Round 10: the approval sheet at 390 px: narrow margins and label column, buttons that wrap.
  check("round 10: the approval sheet fits a 390 px window", [
    qml.includes("readonly property int sheetLabel: sheetNarrow ? px(96) : px(195)"),
    qml.includes("pad: root.sheetNarrow ? 14 : 26"),
    (qml.slice(qml.indexOf("component ApproveBody"), qml.indexOf("component ", qml.indexOf("component ApproveBody") + 10)).match(/labelWidth: root\.px\(195\)/g) || []).length,
    (qml.slice(qml.indexOf("component ApproveBody"), qml.indexOf("component ", qml.indexOf("component ApproveBody") + 10)).match(/Flow \{/g) || []).length >= 4,
    /component Part: Text \{\n        Layout\.topMargin: 10\n[^}]*Layout\.fillWidth: true\n        wrapMode: Text\.WordWrap/.test(qml),
  ], [true, true, 0, true, true]);

  // 0.20.2 fixes: N1 (simulated public call fee + funding check + fee_reserve), N2 (app_private_call activity), P10 (proof time wording).
  const callShort = L.callFeeShortfall(
    { kind: "call", instruction_len: 200, fee: { about: "1208264", at_most: "2034297", spent: "0", payer: "Public/AAA", balance: "1022660", simulated: true } },
    ["Public/AAA"], null, "0.4", null, null, null
  );
  const callShortSpent = L.callFeeShortfall(
    { kind: "call", instruction_len: 200, fee: { about: "464704", at_most: "700000", spent: "500000", payer: "Public/AAA", balance: "1022660", simulated: true } },
    ["Public/AAA"], null, "0.4", null, null, null
  );
  const callCovered = L.callFeeShortfall(
    { kind: "call", instruction_len: 200, fee: { about: "464704", at_most: "784000", spent: "0", payer: "Public/AAA", balance: "1022660", simulated: true } },
    ["Public/AAA"], null, "0.4", null, null, null
  );
  const callFromBridgeNet = L.callFeeShortfall(
    { kind: "call", instruction_len: 200, fee: { about: "1208264", at_most: "2034297" } },
    ["Public/AAA"], null, "0.4", { read: { accounts: [{ account: "Public/AAA", found: true, native: "1022660" }] } }, null, null
  );
  const callEstimating = L.callFeeShortfall(
    { kind: "call", instruction_len: 200, fee: { estimating: true } },
    ["Public/AAA"], { base_fee_exec: 8, base_fee_stor: 8 }, "0.4", { read: { accounts: [{ account: "Public/AAA", found: true, native: "100" }] } }, null, null
  );
  check("N1: simulated call fee estimate, funding check, Approve gating, and fee_reserve line", [
    L.callFeeEstimate(null, 200, { about: "464704", at_most: "784000", simulated: true }),
    L.callFeeEstimate({ base_fee_exec: 8, base_fee_stor: 8 }, 200, { estimating: true }),
    callShort && callShort.short,
    callShort && callShort.message,
    callShortSpent && callShortSpent.message,
    callCovered,
    callFromBridgeNet && callFromBridgeNet.short,
    callEstimating,
    L.canApprove({ request: { kind: "call" }, busy: false, chosen: ["Public/AAA"], risky: false, understood: false, feeShort: callShort }),
    L.canApprove({ request: { kind: "call" }, busy: false, chosen: ["Public/AAA"], risky: false, understood: false, feeShort: null }),
    L.approveWhy({ request: { kind: "call" }, busy: false, chosen: ["Public/AAA"], risky: true, understood: false, feeShort: callShort }),
    SDK.requestLine({ state: "failed", error: "the wallet couldn't send it", error_code: "fee_reserve" }, "the call"),
    qml.includes("function appCallFeeShort(request)"),
    qml.includes("feeShort: appCallFeeShort(appRequest)"),
    qml.includes("root.appCallFeeShort(sheetBody.request)"),
  ], [
    "about 464,704, at most 784,000 LEZ (from a dry run of this call; unused fee stays in your account)",
    "Estimating the fee for this call…",
    true,
    "This account holds 1,022,660 LEZ; up to 2,034,297 is held for the fee while it runs. Add LEZ first.",
    "This account holds 1,022,660 LEZ; this takes 500,000 and up to 700,000 is held for the fee while it runs. Add LEZ first.",
    null,
    true,
    null,
    false,
    true,
    "This account holds 1,022,660 LEZ; up to 2,034,297 is held for the fee while it runs. Add LEZ first.",
    "Names Wallet couldn't send the call: the paying account can't cover the network fee Names Wallet holds.",
    true,
    true,
    true,
  ]);

  const privDone = {
    kind: "app_private_call",
    chain: "lez",
    zone: "lez-0.4.1",
    app: "vesting_ui",
    from: "Public/4gqTipjN111111111111111111111111111111dFxwND",
    to: "Private/675Aaaaa11111111111111111111111111111111119999",
    tx: "d971510000000000000000000000000000000000000000000000000000009e28",
    fee: { paid: "5820200" },
    state: "done",
    at: 1700000000,
  };
  const privWallet = L.activityLine(privDone, 1700000010000);
  const privPayer = L.activityLine(privDone, 1700000010000, privDone.from);
  const privRecv = L.activityLine(privDone, 1700000010000, privDone.to);
  const privFail = L.activityLine({
    kind: "app_private_call",
    chain: "lez",
    zone: "lez-0.4.1",
    app: "vesting_ui",
    from: privDone.from,
    to: privDone.to,
    state: "failed",
    problem: "proof failed",
    at: 1700000000,
  }, 1700000010000);
  check("N2: app_private_call renders in Wallet Activity, on payer page, and without fee debit on receiving private page", [
    privWallet.title,
    privWallet.amount,
    privWallet.sign,
    privWallet.state,
    privWallet.tone,
    privWallet.sub.includes("on LEZ 0.4"),
    privWallet.sub.includes("fee 5,820,200"),
    privWallet.sub.includes("fee paid by Public "),
    privPayer.amount,
    privPayer.sign,
    privRecv.amount,
    privRecv.sign,
    privRecv.sub.includes("fee 5,820,200"),
    privFail.title,
    privFail.state,
    privFail.tone,
    privFail.amount,
    privFail.sign,
    privFail.sub.includes("Proof failed."),
  ], [
    "Private call for vesting_ui",
    "5,820,200",
    "-",
    "Done",
    "good",
    true,
    true,
    true,
    "5,820,200",
    "-",
    "",
    "",
    false,
    "Couldn't send privately for vesting_ui",
    "Didn't go through",
    "bad",
    "",
    "",
    true,
  ]);

  check("P10: private proof time wording unified to 5 to 10 minutes on a recent Mac", [
    qml.includes("a proof needs about 9.5 GB and about 5 to 10 minutes on a recent Mac, and it may be slow or fail here."),
    qml.includes('on this computer: about 5 to 10 minutes on a recent Mac.", "waiting"'),
    qml.includes("and 11 minutes or more"),
    qml.includes('on this computer: about 11 minutes."'),
  ], [true, true, false, false]);
}

// 0.20.3: tidy the top of the Wallet page (one balance, folded account/key details, fewer buttons, accurate wording, responsive widths, version 0.20.3).
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const appMeta = JSON.parse(readFileSync(new URL("./metadata.json", import.meta.url), "utf8"));
  const modMeta = JSON.parse(readFileSync(new URL("../basecamp-module/metadata.json", import.meta.url), "utf8"));
  const libRs = readFileSync(new URL("../basecamp-module/rust-lib/src/lib.rs", import.meta.url), "utf8");

  const addr = "Public/27KREuzK111111111111111111111111111111dE7F";
  const emptyAddr = "Public/Empty1111111111111111111111111111111111";
  const bnFound = { read: { accounts: [{ account: addr, found: true, native: "1139938400" }, { account: emptyAddr, found: false, native: null }] } };
  check("0.20.3: walletHeaderBalance uses only bridgeNet on LEZ 0.4 and never fabricates 0 while unread", [
    L.walletHeaderBalance("0.4", addr, bnFound, { public: { balance: "0" } }, []),
    L.walletHeaderBalance("0.4", addr.slice(7), bnFound, { public: { balance: "0" } }, []),
    L.walletHeaderBalance("0.4", emptyAddr, bnFound, null, []),
    L.walletHeaderBalance("0.4", addr, null, { public: { balance: "0" } }, []),
    L.walletHeaderBalance("0.4", addr, { read: null }, { public: { balance: "0" } }, []),
    L.walletHeaderBalance("0.3", addr, null, null, []),
  ], ["1139938400", "1139938400", "0", null, null, null]);

  check("0.20.3: walletBalanceShown shows Checking… while unread, dots when hidden, grouped LEZ once read", [
    L.walletBalanceShown(null, false),
    L.walletBalanceShown(undefined, false),
    L.walletBalanceShown("", false),
    L.walletBalanceShown("0", false),
    L.walletBalanceShown("1139938400", false),
    L.walletBalanceShown("1139938400", true),
    L.walletBalanceShown(null, true),
  ], ["Checking…", "Checking…", "Checking…", "0 LEZ", "1,139,938,400 LEZ", "•••", "•••"]);

  check("0.20.3: homeAccountSummary formats one-line short account summary", [
    L.homeAccountSummary(addr),
    L.homeAccountSummary(addr.slice(7)),
    L.homeAccountSummary(""),
  ], ["Your account 27KREuzK…dE7F", "Your account 27KREuzK…dE7F", ""]);

  const quote = { public_transfer: { about: "8000", at_most: "18000" } };
  const quoteAboutOnly = { public_transfer: { about: "8000" } };
  check("0.20.3: publicSendCost and getLezIsPrimary promote Get LEZ only when confirmed short of a send", [
    L.publicSendCost(null),
    L.publicSendCost(quote),
    L.publicSendCost(quoteAboutOnly),
    L.publicSendCost({ public_transfer: { about: "0", at_most: "0" } }),
    L.getLezIsPrimary(null, quote),
    L.getLezIsPrimary("0", null),
    L.getLezIsPrimary("500", null),
    L.getLezIsPrimary("17999", quote),
    L.getLezIsPrimary("18000", quote),
    L.getLezIsPrimary("1139938400", quote),
    L.getLezIsPrimary("7999", quoteAboutOnly),
    L.getLezIsPrimary("8000", quoteAboutOnly),
  ], ["", "18000", "8000", "", false, true, false, true, false, false, true, false]);

  const homeCard = qml.slice(qml.indexOf("id: homeAddressCard"), qml.indexOf('RunsOn { net: root.walletNet === "0.4"'));
  check("0.20.3: Wallet header removes Balance line, folds account/initial key under Details, keeps Send primary + Get LEZ link", [
    homeCard.length > 0,
    !homeCard.includes("Balance: "),
    homeCard.includes("Logic.homeAccountSummary(root.walletAddress)"),
    homeCard.includes('root.homeAccountDetailsOpen ? "Details ▾" : "Details ▸"'),
    homeCard.includes("id: homeAccountDetails"),
    homeCard.includes("visible: root.homeAccountDetailsOpen"),
    homeCard.includes('Accessible.name: "Your account"'),
    homeCard.includes('Accessible.name: "Initial key"'),
    homeCard.includes('label: "Send"'),
    homeCard.includes("strong: !root.getLezPrimary"),
    homeCard.includes("visible: root.getLezPrimary"),
    homeCard.includes("visible: !root.getLezPrimary"),
    qml.includes("property bool homeAccountDetailsOpen: false"),
    qml.includes("readonly property bool getLezPrimary: Logic.getLezIsPrimary(walletPublicBalance, feeQuote)"),
    qml.includes("id: eyeButton"),
    !qml.includes("walletAddressBalance"),
  ], [true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true]);

  // 0.22: the Assets list is token-led (tokRow); its copy box is the only Copy there.
  const netAccountBlock = qml.slice(qml.indexOf("id: tokRow"), qml.indexOf("// Opened: what this account can do with this token."));
  const assetsCard = qml.slice(qml.indexOf("id: tokRow"), qml.indexOf("// What runs on LEZ 0.3 only"));
  const sendBlock = qml.slice(qml.indexOf("// ── Send ──"), qml.indexOf("// ── Receive ──"));
  const settingsAccounts = qml.slice(qml.indexOf('Part { text: "Accounts" }'), qml.indexOf('Part { text: "Bridge" }'));
  check("0.20.3: duplicate Copy dropped from Assets header, Send paragraph moved to Send sheet, stale private text removed", [
    netAccountBlock.length > 0,
    !netAccountBlock.includes('text: "Copy"'),
    assetsCard.length > 0,
    !assetsCard.includes("Send pays LEZ from your public account"),
    !assetsCard.includes("Private names and private payments are off"),
    assetsCard.includes("Wallet sends and names are public on LEZ 0.4.1; apps can still make private calls with your private accounts."),
    sendBlock.length > 0,
    sendBlock.includes("Send pays LEZ from your public account to a name, an account ID (Public/…), or an initial key, in the open."),
    sendBlock.includes('root.walletPublicBalance === null ? "Checking…"'),
    settingsAccounts.length > 0,
    !settingsAccounts.includes("Private names and private payments are off"),
    !settingsAccounts.includes("private names and private payments are off"),
    settingsAccounts.includes("A new private account, usable by apps for private calls (wallet sends and names stay public on LEZ 0.4.1)."),
    qml.includes("readonly property bool narrowWindow: root.width > 0 && root.width < 560"),
    qml.includes("id: narrowNav"),
    // 0.21 (R5-2): the wallet page's padding and width follow the Flickable, not its content item.
    qml.includes("readonly property int sidePad: walletFlick.width < 520 ? 16 : 56"),
  ], [true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true]);

  // 0.21.3 to 0.21.5 were app-only releases; 0.21.6 (first Names Wallet test round) changes the
  // module too (Activity hashes and arrivals, profile saves logged, Messages presence).
  // 0.21.8 and 0.21.9 were app-only; 0.21.10 changes the module too (rollback not an arrival).
  // 0.21.20: not seen yet instead of "not applied", sync batches, private senders as aliases.
  // 0.21.21: 0.21.18-0.21.20 and an independent security review's fixes, released together.
  // 0.22.0: Logos's token program (FWX7CE) with DtFUN7 legacy, swap and faucet; module and app both change.
  // 0.23.6: 0.23.5 with 0.21.18-0.21.21 merged in.
  // 0.23.7: pool shares out of the token list, "Your pools" and a page for each.
  // 0.23.8: multi-step token sends finish in one job, honest fees, not-sent copy, duplicate guard.
  // 0.23.9: headless round 1 fixes (faucet profile URL, live registration hold, followed sends, balances, narrow Assets, Send/Swap copy).
  // 0.23.10: a pool job re-reads the token accounts it moves tokens through (round 3 E-b).
  check("0.26.15: the app, and module 0.26.13", [
    appMeta.version,
    appMeta.dependencies[0].version,
    modMeta.version,
    libRs.includes('const MODULE_VERSION: &str = "0.26.13";'),
  ], ["0.26.15", ">=0.26.13", "0.26.13", true]);
}

// Names 0.21 (call_reaches_tokens): a public call that reaches token accounts shows what its trial
// run moves, and Approve waits for that run, with the account it ran with.
{
  const L = await import("./qml/logic.mjs");
  const me = "Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk";
  const other = "Public/7wx3U7qMRWopjKXH67t9WpuNiNyB12pXUhB6CNA1LznR";
  const lines = ["Your VESTTEST: 32,581,543 → 31,581,543", "Vest's own account 9gWAxx…X93E receives 1,000,000 VESTTEST (a new holding)."];
  const call = (trial) => ({ id: "t1", kind: "call", reaches_tokens: true, token_trial: trial, warnings: [], choices: [{ account: me, account_kind: "public", granted: true }] });
  const ready = call({ state: "ready", ok: true, signer: me, lines, why: null });
  check("token call: ready, the tried account ticked: Approve works", [L.tokenTrialProblem(ready, [me]), L.canApprove({ request: ready, chosen: [me], risky: false })], ["", true]);
  check("token call: the sheet shows every trial line", L.tokenTrialLines(ready, [me]), lines);
  check("token call: an account not tried ticked: dim, and says so", [L.canApprove({ request: ready, chosen: [other], risky: false }), L.approveWhy({ request: ready, chosen: [other], risky: false })],
    [false, "The wallet hasn't tried this call with " + other + ". Choose an account it tried, or reject it."]);
  // Two accounts given to the app: the trial with the first fails (it isn't the schedule's), the
  // one with the second is ready; ticking the second approves with its lines.
  const two = { ...ready, token_trial: { state: "failed", ok: false, signer: me, lines: [], why: "The wallet's trial run of this call fails, so it can't be sent: not the beneficiary" },
    token_trials: { [me]: { state: "failed", ok: false, signer: me, lines: [], why: "The wallet's trial run of this call fails, so it can't be sent: not the beneficiary" }, [other]: { state: "ready", ok: true, signer: other, lines: ["Your VESTTEST: 5 → 105"] } } };
  check("token call: each account's own trial decides", [
    L.canApprove({ request: two, chosen: [me], risky: false }),
    L.canApprove({ request: two, chosen: [other], risky: false }),
    L.tokenTrialLines(two, [other]),
    L.tokenTrialFor(two, [other]).signer,
  ], [false, true, ["Your VESTTEST: 5 → 105"], other]);
  const trying = call({ state: "trying", ok: false, signer: me, lines: [], why: "The wallet is trying this call to see what it moves…" });
  check("token call: while the trial runs: dim", [L.canApprove({ request: trying, chosen: [me], risky: false }), L.tokenTrialLines(trying, [me])],
    [false, ["The wallet is trying this call to see what it moves…"]]);
  check("token call: no trial yet: dim", L.canApprove({ request: call(undefined), chosen: [me], risky: false }), false);
  const failed = call({ state: "failed", ok: false, signer: me, lines: [], why: "The wallet's trial run of this call fails, so it can't be sent: refused: recipient has no token holding; initialize it first" });
  // Round 6 (R6-4): the reason is shown once, as the red line (tokenTrialProblem), not again as a bullet.
  check("token call: a failed trial: dim, its reason shown once", [L.canApprove({ request: failed, chosen: [me], risky: false }), L.approveWhy({ request: failed, chosen: [me], risky: false }), L.tokenTrialProblem(failed, [me]), L.tokenTrialLines(failed, [me]), L.tokenTrialLines(failed)],
    [false, failed.token_trial.why, failed.token_trial.why, [], []]);
  check("token call: each account's failed trial has no bullet lines", L.tokenTrialLines(two, [me]), []);
  // Round 6 (R6-1): an old or bare names tool offers the proving tool download on the token sheet.
  const oldTool = call({ state: "failed", ok: false, signer: me, lines: [], why: "Names needs its updated proving tool (about 80 MB, one time) to show what this call moves.", needs_prover: true });
  check("token call: an old names tool: dim, the download offered, the reason once", [
    L.canApprove({ request: oldTool, chosen: [me], risky: false }),
    L.tokenTrialNeedsProver(oldTool, [me]),
    L.tokenTrialProblem(oldTool, [me]),
    L.tokenTrialLines(oldTool, [me]),
  ], [false, true, oldTool.token_trial.why, []]);
  check("token call: no download offered for other failures, a ready trial, or a plain call", [
    L.tokenTrialNeedsProver(failed, [me]),
    L.tokenTrialNeedsProver(trying, [me]),
    L.tokenTrialNeedsProver(ready, [me]),
    L.tokenTrialNeedsProver(call({ state: "ready", ok: true, signer: me, lines, needs_prover: true }), [me]),
    L.tokenTrialNeedsProver({ id: "p1", kind: "call", warnings: [], choices: [] }, [me]),
    L.tokenTrialNeedsProver(null, [me]),
  ], [false, false, false, false, false, false]);
  check("token call: a ready trial that moves nothing says so", L.tokenTrialLines(call({ state: "ready", ok: true, signer: me, lines: [] }), [me]), ["The trial run moves no tokens."]);
  const plain = { id: "p1", kind: "call", warnings: [], choices: [] };
  check("a call reaching no token accounts is unchanged", [L.tokenTrialProblem(plain, [me]), L.tokenTrialLines(plain), L.canApprove({ request: plain, chosen: [me], risky: false })], ["", [], true]);
  // A claim's trial grows every refresh: the ticks (and the warnings box) don't reset for it.
  check("token call: new trial lines don't untick (tick key)", L.requestTickKey(ready) === L.requestTickKey(call({ state: "ready", ok: true, signer: me, lines: ["Your VESTTEST: 1 → 0"] })), true);
  // R6-3 (0.21.1): on LEZ 0.4 the Assets card is drawn from bridge_net_balances (bridgeNetRows), not
  // walletGroups (LEZ 0.3 only): the module's canonical holding shows there by the token's name,
  // apart from the bridged assets (Move, Send back and the receive lines never see it).
  const vt = "A8gixPChaXwPbMSoC1Pt54pP53Kk3KiXcJacfELubVzm";
  const curProg = "FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y";
  const oldProg = "DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD";
  const main = "Public/4gqTipjNAXS9yS7HBzAHwDwNYK9zmShAFDnfuvdFxwND";
  const read = { accounts: [{ account: main, found: true, native: "401712869", tokens: [], other_tokens: 0, canonical: [{ program: curProg, older: false, definition: vt, name: "VESTTEST", decimals: 0, amount: "39577068" }] }] };
  const blocks = L.bridgeNetRows(read, [main]);
  check("R6-3: the canonical holding shows on the 0.4 Assets card by name",
    blocks[0].canonical.map((t) => [t.symbol, t.name, t.amount, t.definition, t.program, t.older]),
    [["VESTTEST", "Token A8gixPCh…bVzm", "39,577,068", vt, curProg, false]]);
  check("R6-3: an older canonical holding keeps its program and older flag",
    L.canonicalAssets([
      { program: curProg, older: false, definition: vt, name: "VESTTEST", amount: "100" },
      { program: oldProg, older: true, definition: vt, name: "VESTTEST", amount: "39577068" },
    ]).map((t) => [t.symbol, t.amount, t.program, t.older]),
    [["VESTTEST", "100", curProg, false], ["VESTTEST", "39,577,068", oldProg, true]]);
  check("R6-3: it is never among the bridged assets", blocks[0].assets.map((a) => a.symbol), ["LEZ"]);
  check("R6-3: a token named like a bridged one doesn't pass for it",
    [L.sendBackSources(L.bridgeNetRows({ accounts: [{ ...read.accounts[0], canonical: [{ definition: vt, name: "wETH", amount: "5" }] }] }, [main]), null).length], [0]);
  check("R6-3: a name not read yet shows the short definition", L.canonicalAssets([{ definition: vt, name: null, amount: "0" }]).map((t) => [t.symbol, t.amount, t.program, t.older]), [["Token A8gixPCh…bVzm", "0", "", false]]);
  check("R6-3: an account not found holds nothing there", L.bridgeNetRows({ accounts: [{ account: main, found: false, canonical: [{ definition: vt, amount: "1" }] }] }, [main])[0].canonical, []);
  // The wallet's private accounts: LEZ from cli_accounts, tokens from cli_token_holdings; no faucet, no Copy.
  const priv = "Private/E4nLMPq8tqSZyD9b8ZtKD3GJqXZb6hQpWTjWfKZuFzLY";
  const accounts = [{ account: main, kind: "public", balance: "401712869" }, { account: priv, kind: "private", balance: "1000", label: "Savings" }, { account: "Private/" + "C".repeat(43), kind: "private", balance: null }];
  const holdings = [{ account: priv, account_kind: "private", definition: vt, name: "VESTTEST", balance: "1000000" }, { account: main, account_kind: "public", definition: vt, name: "VESTTEST", balance: "39577068" }];
  const privRows = L.privateNetRows(accounts, holdings);
  check("private accounts on the 0.4 card: each, after the public ones, with what this wallet knows",
    privRows.map((r) => [r.account, r.title, r.isPrivate, r.copyable, r.assets.map((a) => a.amount), r.canonical.map((t) => [t.symbol, t.amount])]),
    [[priv, "Savings · Private account E4nLMPq8…FzLY", true, false, ["1,000"], [["VESTTEST", "1,000,000"]]],
     ["Private/" + "C".repeat(43), "Private account CCCCCCCC…CCCC", true, false, ["Not read yet"], []]]);
  check("private accounts: none listed, none shown", [L.privateNetRows(null, null), L.privateNetRows([{ account: main, kind: "public" }], holdings)], [[], []]);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("R6-3: the 0.4 Assets card draws the canonical rows and the private accounts, no faucet for a private one", [
    // 0.21.17: the private accounts drawn are the folded view of them (privateNetShown).
    // 0.22: token-led rows (assetRows) over the same blocks; an older program's token says so in its name line.
    qml.includes("model: root.walletTab === \"assets\" && root.poolDetail === \"\" ? root.assetRowsShown : []"),
    qml.includes("bridgeNetView.shown.concat(privateNetView.shown)"),
    L.assetRows([{ account: main, found: true, assets: [], canonical: [{ definition: vt, symbol: "OLD", name: "Token x", amount: "5", base: "5", older: true }] }], [], [], "")[0].name.endsWith("older token program"),
    qml.includes("!tokRow.modelData.viewOnly && !tokRow.modelData.priv"),
    qml.includes("Logic.privateNetRows(cliAccounts, tokenHoldings)"),
    qml.includes('askLater("cli_token_holdings", [""]'),
  ], [true, true, true, true, true, true]);
  check("Main.qml shows the trial lines and why Approve waits", [
    qml.includes("Logic.tokenTrialLines(sheetBody.request, root.appChosen)"),
    qml.includes("Logic.tokenTrialProblem(sheetBody.request, root.appChosen)"),
    qml.includes("What it moves (checked before you sign)"),
    qml.includes("Logic.tokenTrialNeedsProver(sheetBody.request, root.appChosen)"),
    /id: tokenProverBox[\s\S]{0,1600}onPressed: root\.installFullTool\(\)/.test(qml),
    qml.includes("then look again"),
  ], [true, true, true, true, true, false]);
}

// 0.21 round 5: the Wallet page fits a 390-wide window (R5-2) and the version footer isn't drawn
// over content on a narrow one (R5-3).
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const homeCard = qml.slice(qml.indexOf("id: homeAddressCard"), qml.indexOf('RunsOn { net: root.walletNet === "0.4"'));
  const footer = qml.slice(qml.indexOf("// The app's version, bottom right"), qml.indexOf("// The app's version, bottom right") + 600);
  check("R5-2/R5-3: wallet column bound to the Flickable, ids wrap, Copy on its own row when narrow, footer hidden", [
    qml.includes("id: walletFlick"),
    qml.includes("width: Math.max(0, Math.min(walletFlick.width - sidePad * 2, 860))"),
    homeCard.includes("columns: root.narrowWindow ? 1 : 2"),
    (homeCard.match(/wrapMode: TextEdit.WrapAnywhere/g) || []).length,
    !homeCard.includes("Layout.maximumWidth: Math.max(0, parent.width - homeDetailsLink.implicitWidth - 12)"),
    qml.includes('Layout.preferredWidth: 0; wrapMode: Text.WordWrap; color: root.ink; text: "No name on this computer yet.'),
    footer.includes("visible: false"),
  ], [true, true, true, 2, true, true, true]);
}

// 0.21.1 (round 7): an Activity row opens to its full transaction hash with Copy; a row with no
// hash doesn't open; the approval sheet's wait is said honestly; the tool size is the real one.
{
  const L = await import("./qml/logic.mjs");
  const tx = "df1155f40223d8ffbd40f995d19d659e6bc65635319b3889f1473c6970796da8";
  check("activityTx: tx, a bridge's hash, none, not a hash", [L.activityTx({ kind: "app_call", tx }), L.activityTx({ kind: "bridge", hash: "0x" + "ab".repeat(32) }), L.activityTx({ kind: "pay" }), L.activityTx({ tx: "<b>x</b>" }), L.activityTx(null)],
    [tx, "0x" + "ab".repeat(32), "", "", ""]);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Activity row opens to the hash with Copy; sheet wait and tool size honest", [
    qml.includes("readonly property string tx: Logic.activityTx(act.entry)"),
    qml.includes('onPressed: root.copy(act.tx, "Transaction hash")'),
    qml.includes("onClicked: act.open = !act.open"),
    qml.includes("It waits for its block, usually one to three minutes…"),
    qml.includes("up to two minutes"),
    qml.includes("about 100 MB"),
    JSON.parse(readFileSync(new URL("../basecamp-module/rust-lib/src/prover_tool.json", import.meta.url), "utf8")).platforms["macos-arm64"].approx_mb,
  ], [true, true, true, true, false, false, 52]);
}

// Names 0.21.2: Add a token, the History's token moves, and round 8's sheet and page fixes.
{
  const L = await import("./qml/logic.mjs");
  const DEF = "A8gixPChaXwPbMSoC1Pt54pP53Kk3KiXcJacfELubVzm";
  const info = { definition: DEF, name: "VESTTEST", supply: "1000000000", authority: null };
  check("addTokenName / addTokenSummary", [L.addTokenName(info), L.addTokenName({ definition: DEF, name: "" }), L.addTokenName({ definition: DEF, name: "X".repeat(64) }).length, L.addTokenSummary(info), L.addTokenSummary(null)],
    ["VESTTEST", "token A8gixP…bVzm", 24, "VESTTEST · supply 1,000,000,000 · address A8gixP…bVzm · fixed supply", ""]);
  const slots = { read: { token: info, accounts: [
    { account: "Public/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", slot: "holds_this", amount: "500", native: "10" },
    { account: "Public/BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB", slot: "free", native: "4000" },
    { account: "Public/CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC", slot: "free", native: "0" },
    { account: "Public/DDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDD", slot: "holds_other", other: "EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE", other_name: "DEMO", native: "9000" },
    { account: "Public/FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF", slot: "unseen", native: "0" },
  ] }, fund: "2400" };
  const rows = L.addTokenRows(slots, [{ account: "Public/BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB", kind: "public", label: "Savings" }], info);
  check("addTokenRows: what each account can do, in one sentence", rows.map(r => [r.can, r.title.split(" · ")[0]]),
    [["add", "Public AAAAAA…AAAA"], ["set_up", "Savings"], ["", "Public CCCCCC…CCCC"], ["", "Public DDDDDD…DDDD"], ["", "Public FFFFFF…FFFF"]]);
  check("addTokenRows: lines", [rows[0].line, rows[3].line, rows[2].line, rows.every(r => !/initiali[sz]e/i.test(r.line))],
    ["Already holds VESTTEST: 500. Adding it sends nothing.", "Holds DEMO: an account can hold only one token of the network's token program.", "No LEZ here to pay the set-up fee.", true]);
  const listedRows = L.addTokenRows(slots, [], info, [{ definition: DEF, account: "Public/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", state: "ready" }, { definition: DEF, account: "Public/BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB", state: "setting_up" }, { definition: "EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE", account: "Public/CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC", state: "ready" }]);
  check("addTokenRows: accounts already on the list offer nothing more (round 9 T1)", listedRows.slice(0, 3).map(r => [r.can, r.line]),
    [["", "On your list: holds 500 VESTTEST."], ["", "Being set up to receive VESTTEST: waiting for your approval or its block."], ["", "No LEZ here to pay the set-up fee."]]);
  check("addTokenNeedsNew: not when the token is already on the list", L.addTokenNeedsNew([listedRows[0], listedRows[2]]), false);
  check("addTokenNeedsNew: unless an account holds it already (0.22: a free account doesn't hide it)", [L.addTokenNeedsNew(rows), L.addTokenNeedsNew(rows.slice(1)), L.addTokenNeedsNew(rows.slice(2)), L.addTokenNeedsNew([])], [false, true, true, false]);
  const mainRows = L.addTokenRows(slots, [], info, [], "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB");
  check("addTokenRows: the main account is never set up for a token (0.22)", [mainRows[1].can, mainRows[1].line], ["", "Your main account stays for LEZ: VESTTEST gets an account of its own."]);
  check("addTokenFunders: accounts with more than the fund, most first", L.addTokenFunders(rows, "2400").map(r => r.lez), ["9000", "4000"]);
  check("addTokenFunders: none before the fee is read", L.addTokenFunders(rows, null), []);
  const added = L.addedTokenRows(
    [{ definition: DEF, name: "VESTTEST", account: "Public/BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB", state: "ready" },
     { definition: "EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE", name: null, account: "Public/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", state: "setting_up" }],
    [{ account: "Public/BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB", canonical: [{ definition: DEF, amount: "1,234" }] }]);
  check("addedTokenRows: amount from the card's read, 0 until held; receive address said", added.map(r => [r.name, r.amount, r.state, r.receive, r.older]),
    [["VESTTEST", "1,234", "ready", "Receives VESTTEST at Public/BBBBBBBB…BBBB.", false], ["token EEEEEE…EEEE", "0", "setting_up", "Being set up to receive it: waiting for your approval or its block.", false]]);
  const curP = "FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y";
  const oldP = "DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD";
  const addedBoth = L.addedTokenRows(
    [{ definition: DEF, name: "NEWTOK", account: "Public/BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB", state: "ready", program: curP, older: false },
     { definition: DEF, name: "VESTTEST", account: "Public/BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB", state: "ready", program: oldP, older: true }],
    [{ account: "Public/BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB", canonical: [
      { definition: DEF, program: curP, older: false, amount: "50" },
      { definition: DEF, program: oldP, older: true, amount: "1,234" },
    ] }]);
  check("addedTokenRows: matches each row to its own token program and keeps older flag",
    addedBoth.map(r => [r.name, r.amount, r.program, r.older]),
    [["NEWTOK", "50", curP, false], ["VESTTEST", "1,234", oldP, true]]);
  // Round 8 C9: an app call's History line says the tokens its trial run moved for the signer.
  check("activityTokenMoves", [L.activityTokenMoves([{ token: "VESTTEST", change: "+499278", about: true }, { token: "DEMO", change: "-5" }]), L.activityTokenMoves(null), L.activityTokenMoves([{ token: "X", change: "lots" }])],
    ["about +499,278 VESTTEST, -5 DEMO", "", ""]);
  const call = L.activityLine({ kind: "app_call", app: "vesting_ui", state: "done", from: "Public/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", tokens: [{ token: "VESTTEST", change: "+1000000" }] }, Date.now(), "", undefined, false, 12);
  check("activityLine app_call shows the token moves first", call.sub.indexOf("+1,000,000 VESTTEST · on LEZ"), 0);
  const setup = L.activityLine({ kind: "app_call", app: "names_ui", state: "done", from: "Public/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", token_setup: DEF, token_name: "VESTTEST" }, Date.now(), "", undefined, false, 12);
  check("activityLine: the wallet's own set-up says what it was", setup.title, "Set up to receive VESTTEST");
  // Round 8 C2: the tick key changes when an account joins the offered choices, so an untouched
  // sheet ticks a "Shared with this app before" account that arrived late.
  const req = { id: "r1", kind: "connect", choices: [{ account: "Public/A", granted: false }], publisher: null };
  const later = Object.assign({}, req, { choices: req.choices.concat([{ account: "Public/B", shared_before: true }]) });
  const first = L.tickStep(null, req, false, false);
  const step = L.tickStep({ key: first.key, id: "r1", warnings: first.warnings }, later, false, false);
  check("requestTickKey follows the offered accounts; an untouched sheet is ticked again", [L.requestTickKey(req) !== L.requestTickKey(later), step.action, L.preTicked(later, false, "")], [true, "reset", ["Public/B"]]);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml: Add a token wired, pages as wide as the pane, sheet rows wrap, tool line hidden while downloading", [
    qml.includes('askLater("token_info"'), qml.includes('askLater("token_slots"'), qml.includes('askLater("add_token"'), qml.includes('askLater("token_new_account"'), qml.includes('askLater("tokens_added"'),
    qml.includes('hint: "Add a token: paste its token address or LNS name"'), qml.includes('"Set up to receive " + Logic.addTokenName(root.tokAddInfo)'),
    qml.includes('moduleFeatures.indexOf("add_token") >= 0'),
    /initiali[sz]e holding/i.test(qml),
    qml.includes("width: Math.max(0, Math.min(activityFlick.width - sidePad * 2, 680))"),
    qml.includes("width: Math.min(parent.width - 64"),
    qml.includes("implicitHeight: Math.max(root.px(44), choiceLines.implicitHeight + root.px(16))"),
    qml.includes('visible: tokenWhy !== "" && root.installJob === null'),
    qml.includes("visible: tokRow.modelData.added === true; text: \"Remove from list\""),
  ], [true, true, true, true, true, true, true, true, false, true, false, true, true, true]);
}

// 0.21.6 (first Names Wallet test round) #1/#2: a registration whose commit got no answer is
// looked for in the registrations, never sent again; a slow change is followed until it lands.
{
  const L = await import("./qml/logic.mjs");
  const busy = "busy", none = "none";
  check("commitFailure: busy is asked again, no answer is followed, else it failed",
    [L.commitFailure(busy, busy, none), L.commitFailure(none, busy, none), L.commitFailure("refused", busy, none)], ["retry", "follow", "fail"]);
  const follow = { name: "nwtest5337", at: 1000 };
  check("commitFollowState: found once it is a registration under way or a name held; lost after 12 min",
    [L.commitFollowState(follow, [{ name: "nwtest5337" }], [], 2000),
     L.commitFollowState(follow, [], [{ name: "nwtest5337" }], 2000),
     L.commitFollowState(follow, [{ name: "other" }], [], 1000 + 60000),
     L.commitFollowState(follow, [], [], 1000 + L.COMMIT_FOLLOW_MS),
     L.commitFollowState(null, [], [], 0)], ["found", "found", "waiting", "lost", "none"]);
  check("pendingReadDue: while a commit is looked for or a registration is under way (the reveal timer needs the list)",
    [L.pendingReadDue(follow, []), L.pendingReadDue(null, [{ name: "a" }]), L.pendingReadDue(null, []), L.pendingReadDue(null, null)], [true, true, false, false]);
  check("commitFollowLine: plain, says it carries on and what to do if it never shows",
    [L.commitFollowLine(follow, "waiting").includes("continues by itself"), L.commitFollowLine(follow, "lost").includes("Look in Activity before registering again"), /No answer/.test(L.commitFollowLine(follow, "waiting"))], [true, true, false]);
  const asked = 100000;
  check("changeFollowStep: an answered change is read every tick for 40 tries",
    [L.changeFollowStep({ tries: 3 }, 0), L.changeFollowStep({ tries: 40 }, 0), L.changeFollowStep(null, 0)], ["read", "over", "over"]);
  check("changeFollowStep: one with no answer is read every 15 s for 12 minutes",
    [L.changeFollowStep({ unanswered: true, asked, lastRead: asked }, asked + 5000),
     L.changeFollowStep({ unanswered: true, asked, lastRead: asked }, asked + 15000),
     L.changeFollowStep({ unanswered: true, asked, lastRead: asked + 600000, tries: 99 }, asked + 610000),
     L.changeFollowStep({ unanswered: true, asked, lastRead: asked }, asked + L.CHANGE_FOLLOW_MS)], ["wait", "read", "wait", "over"]);
  check("changeDoneLine: the result with its transaction when known",
    [L.changeDoneLine("Saved the profile of jef.", "a".repeat(64)), L.changeDoneLine("Saved.", ""), L.changeDoneLine("Saved.", "not-a-hash")],
    ["Saved the profile of jef. Transaction aaaaaaaa…aaaaaa, in Activity.", "Saved.", "Saved."]);
  check("busyLine: says what is still being confirmed",
    [L.busyLine({ what: "the profile of jef" }), L.busyLine({ name: "alice" }).includes("the change to alice"), L.busyLine(null).includes("another change")],
    ["Wait a moment: the profile of jef is still being confirmed (it can take a few minutes). Press again once it ends.", true, true]);
  check("changeFollowLine: a waiting line, never the red no-answer one", /No answer|may still be working/.test(L.changeFollowLine("the profile of jef")), false);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml #1: the commit carries its name, account and term; no answer is followed; the registrations are read at open and every 20 s",
    [qml.includes("function registerName(nameArg, ownerArg, termArg)"),
     qml.includes('againWhenFree("register_name:" + name, function() { registerName(name, owner, term) })'),
     qml.includes("var still = missing === name"),
     qml.includes("commitFollow = { name: name, at: Date.now() }"),
     qml.includes("running: root.bridgeReady && Logic.pendingReadDue(root.commitFollow, root.pendingNames)"),
     /loadWallet\(false\)\n(\s*\/\/[^\n]*\n)+\s*loadMine\(\)/.test(qml)], [true, true, false, true, true, true]);
  check("Main.qml #2: a change with no answer is followed, then ends with its result",
    [qml.includes("if (message === moduleNoAnswer && pending === job) {"), qml.includes("Logic.changeFollowStep(job, Date.now())"), qml.includes("Logic.changeDoneLine(")], [true, true, true]);
  check("Main.qml #1/#2: a retry while another change is followed waits its turn; a press says why; the read-back doesn't replace another page",
    [qml.includes('againWhenFree("register_name:" + name, function() { registerName(name, owner, term) })\n            } else\n                say(Logic.busyLine(pending), "waiting", "register")'),
     qml.includes("if ((record !== null && record.name === job.name) || missing === job.name)\n            read(job.name)"),
     /function change\(method, args, name, settled, done\) \{\n[^\n]*\n\s*if \(busy\) \{\n\s*say\(Logic\.busyLine\(pending\), "waiting"\)/.test(qml)], [true, true, true]);
}

// 0.21.6 #3/#10: every LEZ send sheet shows the network fee the same way, realistic (4,432 was
// paid at a base fee of 8, the sheet had said about 8,000), and a name's sheet its account.
{
  const L = await import("./qml/logic.mjs");
  const quote = { base_fee_exec: 8, public_transfer: { about: "8000", at_most: "18000" }, private_transfer: { about: "900", at_most: "1200" } };
  check("sendFeeLine: public, from the chain's base fee (4,432 at 8), with the ceiling",
    L.sendFeeLine(quote, false), "about 4,432, at most 18,000. It comes on top of the amount.");
  check("sendFeeLine: no base fee falls back to the quote's estimate; private keeps the proof's estimate; no quote is \"\"",
    [L.sendFeeLine({ public_transfer: { about: "8000", at_most: "18000" } }, false), L.sendFeeLine(quote, true), L.sendFeeLine(null, false)],
    ["about 8,000, at most 18,000. It comes on top of the amount.", "about 900 (at most 1,200 if fees climb before it lands)", ""]);
  check("sendFeeLine: billed bytes at the storage base fee when the quote gives it",
    L.sendFeeLine({ base_fee_exec: 8, base_fee_stor: 10, public_transfer: { about: "8000", at_most: "18000" } }, false), "about 5,540, at most 18,000. It comes on top of the amount.");
  check("sendFeeLine: a ceiling below the estimate isn't shown", L.sendFeeLine({ base_fee_exec: 100, public_transfer: { about: "1", at_most: "2000" } }, false), "about 55,400. It comes on top of the amount.");
  check("sendNameAccountLine: the account a name pays, or why not",
    [L.sendNameAccountLine({ name: "jefdiesel", account: "7tMz", state: "ok" }), L.sendNameAccountLine({ name: "x", state: "reading" }), L.sendNameAccountLine({ name: "x", state: "none" }).startsWith("None: x takes no public payments")],
    ["Public/7tMz", "Reading x…", true]);
  check("jobProblem: a nonce already pending is said plainly",
    L.jobProblem({ problem: "The payment didn't go through: the sequencer did not accept the transfer", log_tail: "Error: ...\nRefused by the mempool: Account 4gqT nonce 39 is already pending" }, "It didn't go through"),
    "Another payment from this account is still waiting for its block, so the chain refused this one. Nothing was sent. Try again in a minute.");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml #3: one fee line on both sheets, the row never hidden while reading, the name's account shown, a review starts clean",
    [(qml.match(/Logic\.sendFeeLine\(/g) || []).length, qml.includes('label: root.sendKind === "token" ? "Goes to" : "Its account"'), qml.includes('"Reading the chain\'s fees…" : ""'), /function sendReview\(\) \{[\s\S]{0,300}say\("", false\)\n\s*loadFee\(\)/.test(qml)],
    [2, true, true, true]);
}

// 0.21.6 #4/#5: profile, entry and page saves are listed with their fee and transaction; a
// payment's row opens on its hash (the module reads it from the job's log).
{
  const L = await import("./qml/logic.mjs");
  const at = Math.floor(Date.now() / 1000) - 60;
  const prof = L.activityLine({ kind: "name_profile", chain: "lez", zone: "lez-0.4.1", from: "Public/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", name: "nwtest5337", hash: "ab".repeat(32), fee: { paid: "52000" }, state: "done", at }, Date.now(), "", undefined, false, 12);
  check("activityLine: a profile save is listed with its fee, on LEZ 0.4", [prof.title, prof.amount, prof.sign, prof.state, prof.sub.includes("fee 52,000")], ["Saved the profile of nwtest5337", "52,000", "-", "Done", false]);
  const entry = L.activityLine({ kind: "name_text", chain: "lez", name: "jef", key: "bio", fee: { paid: "9" }, state: "done", at }, Date.now(), "", undefined, false, 12);
  check("activityLine: an entry save names its key", [entry.title, entry.sub.startsWith("on LEZ 0.3, bio")], ["Saved an entry on jef", true]);
  check("activityTx: a payment row opens on the hash the module recorded",
    [L.activityTx({ kind: "pay_account", hash: "5eac9543579224457bf057d301bf31f54d51a3616c62becacbf89fb4bb12c886" }), L.activityTx({ kind: "pay" })],
    ["5eac9543579224457bf057d301bf31f54d51a3616c62becacbf89fb4bb12c886", ""]);
  const libRs = readFileSync(new URL("../basecamp-module/rust-lib/src/lib.rs", import.meta.url), "utf8");
  const actRs = readFileSync(new URL("../basecamp-module/rust-lib/src/activity.rs", import.meta.url), "utf8");
  check("module #4/#5: jobs' hashes recorded, saves logged, the first read in a run is never a plain arrival, reads older than an entry move no mark",
    [libRs.includes("cli::job_tx_hash(&log)"), libRs.includes('self.change_name_logged(&name, "name_profile"'), actRs.includes("let (rise, closed_since) = if first_this_run(dir, &key) {"), actRs.includes('"name_profile" | "name_text" | "name_page"')],
    [true, true, true, true]);
}

// Send reads what Receive (here and in the phone app) gives out: an account with its initial key after it,
// and Receive's `lez:` codes. A key of another account, or another token's code, is refused, never paid by the address.
{
  const L = await import("./qml/logic.mjs");
  const key = "00" + "07".repeat(32), other = "00" + "08".repeat(32), id = L.keyAccountId(key);
  const def = "9ANdXnWBPygeh3mJEDqAtk2AHG6uzZATeyUNyfvZBRVJ", def2 = "DbPGo6FeRLp7NaUWxQGC1WXpJkSQe1jbAqYVMQkCuuPw";
  const want = { kind: "initial_key", account: id, publicAccount: "Public/" + id, key };
  check("Send: Public/<id> <its initial key> is that account's initial key",
    ["Public/" + id + " " + key, "  Public/" + id + "\n" + key.toUpperCase() + " ", id + " " + key].map((t) => L.parseRecipient(t)), [want, want, want]);
  check("Send: an account with another account's key, a 64-hex key, another key type or two keys is refused",
    [other, "07".repeat(32), "01" + "07".repeat(32), key + " " + key].map((k) => L.parseRecipient("Public/" + id + " " + k, { acceptBarePublic: true }).kind), ["invalid", "invalid", "invalid", "invalid"]);
  check("Send: the mismatch is said", L.parseRecipient("Public/" + id + " " + other).error, "That initial key belongs to another account than the one before it. Ask for them again.");
  check("Send: Receive's own codes", [L.parseRecipient("lez:" + id), L.parseRecipient("lez:" + id + "?token=" + def, { token: def })].map((p) => p.publicAccount), ["Public/" + id, "Public/" + id]);
  check("Send: a token's code is refused for LEZ and for another token, a broken one too",
    [L.parseRecipient("lez:" + id + "?token=" + def), L.parseRecipient("lez:" + id + "?token=" + def, { token: def2 }), L.parseRecipient("lez:" + id + "?token="), L.parseRecipient("lez:nope")].map((p) => p.error),
    ["That code is for receiving a token, not LEZ.", "That code is for receiving a different token.", "That receive code isn't complete. Copy it again.", "That receive code isn't complete. Copy it again."]);
  check("Send a token: its own code goes; an initial key says to ask for the address",
    [L.tokenToProblem("lez:" + id + "?token=" + def, def), L.tokenToProblem("lez:" + id + "?token=" + def, def2) !== "", ...[key, "Public/" + id + " " + key].map((t) => L.tokenToProblem(t, def))],
    ["", true, ...Array(2).fill("An initial key is only for LEZ. To send a token, ask for the address: Public/ and the account ID.")]);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const isAccount = new Function("Logic", "return " + qml.slice(qml.indexOf("function payIsAccount(to)"), qml.indexOf("/// Why the account or initial key in the Pay field")))(L);
  check("Main.qml: a code or a pair that can't be paid is said as that, never looked up as a name",
    ["lez:" + id + "?token=" + def, "Public/" + id + " " + other, id + " " + other, "jef", "blog.alice"].map(isAccount), [true, true, true, false, false]);
  check("Main.qml: Send reads To for the token it sends, and another From reads To again as it was typed",
    [(qml.match(/token: (root\.)?sendKind === "token" \? (root\.)?sendDefinition : ""/g) || []).length, qml.includes("Logic.tokenToProblem(sendTo.text, definition)"), qml.includes("root.openSend(modelData, sendTo.text.trim())")], [2, true, true]);
}

// 0.21.6 #6: Receive on LEZ 0.4 has the account in full, Copy that says "Copied", and a QR code
// made in the app (qr.mjs, checked module for module against qrcode-generator 2.0.4 when written).
{
  const Q = await import("./qml/qr.mjs");
  const { createHash } = await import("node:crypto");
  const id = "4gqTipjNAXS9yS7HBzAHwDwNYK9zmShAFDnfuvdFxwND";
  const q = Q.qrRows("lez:" + id);
  const finder = ["1111111", "1000001", "1011101", "1011101", "1011101", "1000001", "1111111"];
  check("qrRows: version 4 (33 modules), square, the three finder patterns",
    [q.version, q.size, q.rows.length, q.rows.every((r) => r.length === 33),
     finder.every((f, i) => q.rows[i].slice(0, 7) === f && q.rows[i].slice(26) === f && q.rows[26 + i].slice(0, 7) === f)],
    [4, 33, 33, true, true]);
  check("qrRows: the pinned code of the account (same as qrcode-generator 2.0.4, mask 2)",
    [q.mask, createHash("sha256").update(q.rows.join("\n")).digest("hex")], [2, "34466f75b9d2e694c456d86de4947dbd502b9aaf42eb9707750179f399b1a037"]);
  const big = Q.qrRows("x".repeat(300));
  check("qrRows: a longer text takes a version with version bits (13), and nothing past version 40",
    [big.version, createHash("sha256").update(big.rows.join("\n")).digest("hex"), Q.qrRows("x".repeat(3000))],
    [13, "a6c4c99a50e77d18b6ddfdcbd85fffbd3b4da81e4eabc96b030a3f559d2b7fbb", null]);
  const L = await import("./qml/logic.mjs");
  check("chainNodeDown: the module's node-not-running answers, not other errors",
    [L.chainNodeDown("Basecamp's Logos Blockchain node isn't running (blockchain_module isn't loaded). Start it in Basecamp's Blockchain app, then try again. Nothing was sent."), L.chainNodeDown("the node refused the key")], [true, false]);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml #6/#9: Receive reachable from the Wallet home with a QR; Copy says Copied; Get LEZ named for what it is; node down in neutral",
    [qml.includes('import "qr.mjs" as Qr'), qml.includes('label: "Receive"\n                                onPressed: root.openReceive04("")'),
     qml.includes("rows: root.receiveQr !== null ? root.receiveQr.rows : []"), qml.includes('text: (fact.ownAt !== "" ? root.ownCopied(fact.ownAt) : root.copiedWhat === fact.label) ? "Copied" : "Copy"'),
     /label: "Get LEZ"|text: "Get LEZ"/.test(qml), qml.includes('kind: Logic.chainNodeDown(root.chainError) ? "" : "problem"')],
    [true, true, true, true, false, true]);
}

// 0.21.6 #7: the retired LEZ 0.3 is shown as retired; every built-in switch is asked first with
// what changes; the footer names the network in use.
{
  const L = await import("./qml/logic.mjs");
  check("NETWORK_CHOICES: LEZ 0.3 is marked retired, LEZ 0.4.1 is not", L.NETWORK_CHOICES.map((c) => !!c.retired), [false, true, false]);
  check("networkSwitchLine: to the retired one says so and what goes away; back says nothing is moved",
    [L.networkSwitchLine("lez-0.4", "lez-0.3").startsWith("LEZ 0.3 is retired"), L.networkSwitchLine("lez-0.4", "lez-0.3").includes("Collectibles and the bridge from Logos aren't there"),
     L.networkSwitchLine("lez-0.3", "lez-0.4")],
    [true, true, "Switching shows LEZ 0.4.1's wallet, names and balances instead of LEZ 0.3's. Nothing is moved or sent, and you can switch back here at any time."]);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml #7: a pick asks first, Switch / Stay, the footer follows the network",
    [qml.includes("netConfirm = id"), qml.includes('label: "Switch to " + Logic.networkChoiceName(root.netConfirm)'), qml.includes('return "LEZ 0.3 · old testnet"'),
     /pickNetwork\(id\) \{[\s\S]{0,700}setWalletNet\(/.test(qml)],
    [true, true, true, false]);
}

// 0.21.6 #8: Settings → Bridge labels the bridge's check words, at normal size.
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml #8: check words labelled, not 24 px bold",
    [qml.includes('label: "Check words"'), qml.includes("The bridge's check words: they match the bridge's web page."),
     /active_row\.words_text\) : ""\n\s*color: root\.ink\n\s*font\.family: root\.sans\n\s*font\.pixelSize: root\.px\(24\)/.test(qml)], [true, true, false]);
}

// 0.21.6 #11: Messages says why it is offline and what to do; a sent message doesn't say Sent
// while the header says Offline.
{
  const L = await import("./qml/logic.mjs");
  check("msgOfflineLine: module not running, the node's error, not connected yet; nothing when online",
    [L.msgOfflineLine({ state: "offline", presence: "down" }).startsWith("Basecamp's messaging module (delivery_module) isn't running"),
     L.msgOfflineLine({ state: "offline", presence: "up", error: "no peers." }).startsWith("The messaging node stopped: no peers. It tries again"),
     L.msgOfflineLine({ state: "offline" }).startsWith("The messaging node isn't connected"),
     L.msgOfflineLine({ state: "online" }), L.msgOfflineLine(null)], [true, true, true, "", ""]);
  check("msgStateInfo: sent while offline says the node has it; online says Sent",
    [L.msgStateInfo({ direction: "out", state: "sent" }, "offline").label, L.msgStateInfo({ direction: "out", state: "sent" }, "online").label, L.msgStateInfo({ direction: "out", state: "sent" }).label],
    ["Handed to the messaging node", "Sent", "Sent"]);
  const msgRs = readFileSync(new URL("../basecamp-module/rust-lib/src/msg.rs", import.meta.url), "utf8");
  check("module #11: msg_status says whether the messaging module answers", msgRs.includes('"presence": match presence {'), true);
  // 0.21.19: the messaging pass (RLN membership) line.
  const P = "ab".repeat(32);
  check("msgRlnLine: nothing when RLN is off or the node is offline; the four states with their kinds",
    [L.msgRlnLine({ state: "online", rln: { state: "off" } }).state,
     L.msgRlnLine({ state: "offline", rln: { state: "active", text: "x" } }).state,
     L.msgRlnLine(null).state,
     L.msgRlnLine({ state: "online", rln: { state: "active", text: "Messaging pass active: up to 100 messages every 10 minutes." } }).kind,
     L.msgRlnLine({ state: "online", rln: { state: "in_progress", text: "Getting…" } }).kind,
     L.msgRlnLine({ state: "online", rln: { state: "refused", text: "No messaging pass yet: x.", retry: true } }).kind,
     L.msgRlnLine({ state: "online", rln: { state: "refused", text: "y", retry: false } }).retry],
    ["", "", "", "done", "working", "problem", false]);
  const nf = L.msgRlnLine({ state: "online", rln: { state: "needs_funds", text: "No free messaging pass (z).", payer: P, required: "182000000", balance: "5" } });
  check("msgRlnLine: needs funds names the account and amounts from the fields",
    [nf.kind, nf.retry, nf.funds, nf.text.endsWith("Send 182,000,000 to " + P + " (it holds 5).")],
    ["waiting", true, { payer: P, required: "182000000", balance: "5" }, true]);
  check("msgRlnLine: a malformed account or amount shows no account",
    [L.msgRlnLine({ state: "online", rln: { state: "needs_funds", payer: "nope", required: "1" } }).funds,
     L.msgRlnLine({ state: "online", rln: { state: "needs_funds", payer: P, required: "1e9" } }).funds], [null, null]);
  check("module 0.21.19: RLN on (preset logos.test, Mix off) and msg_status carries the pass",
    [msgRs.includes('"preset":"logos.test"'), msgRs.includes('"mix":false'), msgRs.includes('"rln": self.rln_status()')], [true, true, true]);
}

// 0.21.6 #12/#13: narrow pages (700 and 390 px windows) stack what was side by side; a free
// name's payer can afford it; a taken name says so.
{
  const L = await import("./qml/logic.mjs");
  check("affordableIndex: keeps a payer that can afford it, else the first that can, else stays",
    [L.affordableIndex(["831016", "391794605"], "1000000", 0), L.affordableIndex(["831016", "391794605"], "1000000", 1), L.affordableIndex(["1", "2"], "1000000", 1), L.affordableIndex([null, "5"], "", 0)],
    [1, 1, 1, 0]);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml #12: narrow pages: margins, Facts stacked, edit tabs and Save wrap, profile form one column, NFT program ID on its own line",
    [qml.includes("readonly property bool narrowContent: root.width > 0 && pageColumnWidth < 520"),
     qml.includes("width: Math.max(0, Math.min(parent.width - sidePad * 2, root.tool === \"settings\" ? 1040 : 820))"),
     qml.includes("property bool stacked: root.narrowContent && labelWidth >= 120"),
     /id: profileForm\s+visible: root\.editTab === "profile"\s+Layout\.fillWidth: true\s+Layout\.maximumWidth: 660/.test(qml),
     !qml.includes("profileFields"),
     qml.includes(`Field { id: nftProgramField; Layout.fillWidth: true; Layout.minimumWidth: 0; hint: "A collection's link, or the program's ID"; code: true }`),
     qml.includes("maximumLineCount: root.narrowContent ? 6 : 3"),
     qml.includes("property int pad: root.narrowContent ? 14 : 26")],
    [true, true, true, true, true, true, true, true]);
  // Profile (0.26.4).
  check("profile: what fits on a name is said before anything is sent", [
    Logic.profileOver({ bio: "hi", "msg.pq.1": "x".repeat(437) }, { avatar: "a".repeat(4200), banner: "b".repeat(4900) }),
    Logic.profileOver({ page: "x".repeat(2000) }, { avatar: "a".repeat(4200), banner: "b".repeat(4900) }) !== "",
    Logic.profileOver({ banner: "b".repeat(4900), old: "x".repeat(6000) }, { banner: "" }),
    Logic.profileOver(Object.fromEntries(Array.from({ length: 16 }, (_, i) => ["k" + i, "v"])), { bio: "x" }) !== "",
  ], ["", true, "", true]);
  check("profile: a bio is counted in bytes", [Logic.bytesLeft("é".repeat(256)), Logic.bytesLeft(""), Logic.bytesLeftLine("a".repeat(500)), Logic.bytesLeftLine("a".repeat(530)), Logic.bytesLeftLine("hi")], [0, 512, "12 left.", "Too long by 18.", ""]);
  check("profile: the names that can be edited, the main one first", Logic.editableNames("b", [{ name: "a" }, { name: "b" }], [{ name: "c", registering: true }, { name: "d" }, { name: "a" }]), ["b", "a", "d"]);
  check("profile: names.open with edit opens the profile and fills in nothing", [
    /params\.edit \|\| ""\) === "profile"/.test(qml), qml.includes("root.openProfileOf(own)"), !/params\.(bio|avatar|banner|display)/.test(qml)], [true, true, true]);
  check("Main.qml #13: Taken said plainly; Reading… ends with the answer; an affordable payer first",
    [qml.includes('text: "Taken: registered to someone else."'), qml.includes('notice === sentence("Reading " + name + "…")'), qml.includes("Logic.affordableIndex(balances, regShortfall.needed")], [true, true, true]);
}

// 0.21.6 #14/#15: Watch refuses the wallet's own account with a reason and shows a watched
// account's balance; the Names list shows each name's term; Profile with no name says so on top.
{
  const L = await import("./qml/logic.mjs");
  const own = ["Public/4J7bBasYNCYsBH9CH3wTF6DRuC6apgAqB7YJXsATEZ75"];
  check("watchOwnLine: own account (with or without Public/) is said and not kept; another is fine",
    [L.watchOwnLine("4J7bBasYNCYsBH9CH3wTF6DRuC6apgAqB7YJXsATEZ75", own).startsWith("That's one of your own accounts"), L.watchOwnLine("7tMze4k9NfRgHEqoUhDrPKX8p2Lw7HYhZPYCZuCwQXTo", own)], [true, ""]);
  check("ownWatched: the wallet's own accounts left in the watch list, to take off",
    L.ownWatched(["4J7bBasYNCYsBH9CH3wTF6DRuC6apgAqB7YJXsATEZ75", "7tMze4k9NfRgHEqoUhDrPKX8p2Lw7HYhZPYCZuCwQXTo"], own), ["4J7bBasYNCYsBH9CH3wTF6DRuC6apgAqB7YJXsATEZ75"]);
  check("watchedBalanceLine: LEZ and tokens; not found; unread",
    [L.watchedBalanceLine({ found: true, assets: [{ symbol: "LEZ", amount: "393,599,653" }], canonical: [{}] }), L.watchedBalanceLine({ found: false, assets: [] }).startsWith("Nothing here yet"), L.watchedBalanceLine(null)],
    ["Holds 393,599,653 LEZ and 1 token.", true, "Not read yet."]);
  const dated = (ms) => "D" + ms;
  check("nameTermLine: permanent, held until, grace, lapsed, unread",
    [L.nameTermLine({ never: true }, dated), L.nameTermLine({ expires: 5 }, dated), L.nameTermLine({ in_grace: true, expires: 5 }, dated).startsWith("In its 30-day grace"), L.nameTermLine({ lapsed: true }, dated), L.nameTermLine(null, dated)],
    ["Permanent", "Held until D5", true, "Lapsed", ""]);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml #14/#15: Watch answers every press; terms in the list; Profile's empty state on the page",
    [qml.includes("Logic.watchOwnLine(account, Logic.publicAccounts(cliBalance, cliAccounts))"), qml.includes("Logic.watchedBalanceLine(root.bridgeNetView.shown.filter(function(a) { return a.account === watchedRow.modelData.account })[0] || watchedRow.modelData)"),
     qml.includes("Logic.nameTermLine(root.nameTerms[myName.modelData.name], root.dated)"), qml.includes('visible: root.section === "profile" && root.editableNames.length === 0'), qml.includes('say("Register a name first.", true)')],
    [true, true, true, true, false]);
}

// 0.21.6 #16/#17: Advanced says what its fields hold; a new action clears the last finished lines.
{
  const L = await import("./qml/logic.mjs");
  check("unfinishedResults: a finished 'is yours.' goes when the next action starts; a problem stays",
    L.unfinishedResults({ a: { kind: "done", text: "a is yours." }, b: { kind: "problem", text: "b: didn't land" } }), { b: { kind: "problem", text: "b: didn't land" } });
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml #16/#17: no 'Leave these blank' over filled fields; wallet files offered only where used; say(working) clears finished lines",
    [qml.includes("Leave these blank"), qml.includes('Hint { text: root.namesNet === "0.4" ? "Not used on this chain'), /if \(how === "working"\)\n\s*clearFinishedLines\(\)/.test(qml)],
    [false, true, true]);
}

// 0.21.6 #5 (Jef's choice): money that came while Names was closed is one row, told so, with its
// window; the module keeps the baseline (activity-seen.json, with the folder it was written in).
{
  const L = await import("./qml/logic.mjs");
  const since = Math.floor(new Date(2026, 11, 9, 11, 47).getTime() / 1000), at = Math.floor(new Date(2026, 11, 10, 9, 2).getTime() / 1000);
  const row = L.activityLine({ kind: "arrived", chain: "lez", zone: "lez-0.4.1", to: "Public/4gqTipjNAXS9yS7HBzAHwDwNYK9zmShAFDnfuvdFxwND", amount: "250", state: "arrived", while_closed: true, since, at }, Date.now(), "", undefined, false, 12);
  check("activityLine: arrived while closed is labelled, with the window in local time",
    [row.title, row.sub.includes("between 9 Dec 11:47 and 10 Dec 09:02"), row.amount, row.sign], ["Arrived while Names was closed", true, "250", "+"]);
  const plain = L.activityLine({ kind: "arrived", chain: "lez", to: "Public/A", amount: "5", state: "arrived", at }, Date.now(), "", undefined, false, 12);
  check("activityLine: an ordinary arrival keeps its title, no window", [plain.title, plain.sub.includes("between")], ["Arrived", false]);
  check("whenShown: seconds or ms, nothing for none", [L.whenShown(since), L.whenShown(since * 1000), L.whenShown(0)], ["9 Dec 11:47", "9 Dec 11:47", ""]);
  const actRs = readFileSync(new URL("../basecamp-module/rust-lib/src/activity.rs", import.meta.url), "utf8");
  check("module #5: baseline kept per folder; first read in a session tells a rise only against it",
    [actRs.includes('dir.join("activity-seen.json")'), actRs.includes("(Some(_), Some(since)) => (rise, Some(since)),"), actRs.includes('entry["while_closed"] = Value::Bool(true);'),
     actRs.includes("fn a_copied_profile_has_no_baseline()"), actRs.includes("fn a_rise_a_logged_receive_explains_is_no_extra_row()")],
    [true, true, true, true, true]);
}

// Round 2 rechecks: an overdue step 2 says it is still being tried.
{
  const L = await import("./qml/logic.mjs");
  const item = { ready_at: 1000000 };
  check("registerProgressLine: overdue step 2", [
    L.registerProgressLine(item, () => "14:21", null, 1000000 + 120000),
    L.registerProgressLine(item, () => "14:21", null, 1000000 - 1000),
    L.registerProgressLine(item, () => "14:21", null),
  ], [
    "Step 1 of 2 sent. Step 2 goes out by itself: it waits for the network's next block, or for the wallet to finish something else. Keep Names open.",
    "Step 1 of 2 sent. Finishing at 14:21. Keep Names open.",
    "Step 1 of 2 sent. Finishing at 14:21. Keep Names open.",
  ]);
}

// 0.26.14: a server that is behind, a press that came too early, and a registration Names was closed on.
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const item = { name: "alice", ready_at: 1000000 };
  check("server behind: the row says why step 2 waits, and nothing else says it", [
    L.registerProgressLine(item, () => "14:21", null, 1120000, true), L.registerProgressLine(item, () => "14:21", { text: "alice is yours." }, 1120000, true),
    L.pendingRowSummary({ name: "alice", stage: "committed", landed: true, ready_at: 1000000 }, { nowMs: 1120000, behind: true }).line.includes("The network's server is behind"), L.pendingRowSummary({ name: "alice", stage: "committed", landed: true, ready_at: 1000000 }, { nowMs: 1120000 }).line.includes("server is behind"),
    L.serverBehind("the network's server is behind, so nothing was sent yet"), L.serverBehind("waiting for the chain's next block (one a minute) before sending"), L.serverBehind(undefined)],
    ["Step 1 of 2 sent. The network's server is behind. Step 2 goes out as soon as it catches up. Keep Names open.", "alice is yours.", true, false, true, false, false]);
  check("step 1 sent: the wait the module chose", [/A public commit waits 5 minutes; step 2/.test(L.commitSentLine("alice", "1 year", 5)), /waits 5 minutes/.test(L.commitSentLine("alice", "1 year", undefined)), /server is behind, so the wait is 15 minutes instead of 5; step 2/.test(L.commitSentLine("alice", "1 year", 15))], [true, true, true]);
  const busy = "The wallet is busy; still working.";
  check("pressed before Names had read its tool: asked again", [L.stillStarting("Still reading the names CLI's version; this updates in a moment.", busy), L.stillStarting(busy, busy), L.stillStarting("there is a wallet in /x already", busy), L.stillStarting("the names module didn't answer", busy)], [true, true, false, false]);
  check("the early press ends after 30 seconds, for both", [/stillStarting\(message, moduleBusy\)[\s\S]{0,200}createWalletNow\(dir, fresh, until\)/.test(qml), /stillStarting\(message, moduleBusy\)[\s\S]{0,200}restoreWalletNow\(phrase, until\)/.test(qml), (qml.match(/Names is still starting\. Press (Create|Restore) my wallet again\./g) || []).length], [true, true, 2]);
  const kept = L.registerBegunRead('{"name":"alice","registry":"R"}');
  check("closed before step 1 was sent: said, unless it shows or belongs elsewhere", [
    L.registerBegunLine(kept, "R", [], []), L.registerBegunLine(kept, "R", [], [{ name: "alice" }]), L.registerBegunLine(kept, "R", [{ name: "alice" }], []), L.registerBegunLine(kept, "S", [], []), L.registerBegunLine(null, "R", [], []),
    L.registerBegunRead(""), L.registerBegunRead("{"), L.registerBegunRead('{"name":"A B","registry":"R"}')],
    ["Your registration of alice wasn't sent. Press Register again.", "", "", "", "", null, null, null]);
}

// 0.21.7: the pay-address write made with Make main has its own Activity title.
{
  const L = await import("./qml/logic.mjs");
  const row = L.activityLine({ kind: "name_text", chain: "lez", name: "nt38851", key: "pay", fee: "337968", state: "done", at: 1 }, Date.now(), "", undefined, false, 12);
  {
    const on = L.activityLine({ kind: "name_text", chain: "lez", name: "nt38851", key: "msg", from: "Public/A", fee: { paid: "416000" }, state: "done" });
    check("activityLine: messages turned on", [on.title, on.sub.includes(", so people can message it by name"), on.amount], ["Turned on messages for nt38851", true, "416,000"]);
  }
  check("activityLine: pay entry", [row.title, row.sub.includes(", so people can pay it by name"), row.amount], ["Recorded where to pay nt38851", true, "337,968"]);
}

// 0.21.7: a timed-out call is looked for, a busy wallet retried; only a real refusal fails.
{
  const L = await import("./qml/logic.mjs");
  const B = "The wallet is busy; still working.", N = "No answer from the wallet yet: it may still be working on it. Look before trying again.";
  check("commitFailure: timeouts and busy", [
    L.commitFailure(B, B, N), L.commitFailure(N, B, N), L.commitFailure("async callMethod timed out", B, N),
    L.commitFailure("the wallet is busy; still working", B, N), L.commitFailure("Not enough to finish: needs 5 more", B, N)],
    ["retry", "follow", "follow", "retry", "fail"]);
  // 0.21.8: a sequencer that didn't answer may still have taken the commit: looked for.
  check("commitFailure: the line was cut during the send", L.commitFailure("the sequencer gave no answer while this was sent, so it may have gone through (the names CLI failed: 1: connection closed before message completed)", B, N), "follow");
  check("commitFailure: sequencer didn't answer", L.commitFailure("Could not reach the sequencer: it didn't answer within 60 s", B, N), "follow");
  check("commitFailedLine", L.commitFailedLine("nt1", "Refused by the mempool."), "nt1 wasn't registered: Refused by the mempool. Look in Activity for any fee, then search the name to try again.");
}

// 0.21.7: an app call's row shows its fee (paid, or about from the trial run).
{
  const L = await import("./qml/logic.mjs");
  const base = { app: "vesting_ui", chain: "lez", from: "Public/4gqTipjNAXS9yS7HBzAHwDwNYK9zmShAFDnfuvdFxwND", kind: "app_call", state: "done", tokens: [{ about: true, change: "-1000", definition: "A8gix", token: "VESTTEST" }], tx: "c4e3680c000d6aed6224a10868c337b40abc2c799134cfa0577b7a918ab257bc", zone: "lez-0.4.1", at: 1 };
  const about = L.activityLine(Object.assign({}, base, { fee: { about: "1466032", at_most: "2468646", paid: null } }), Date.now(), "", undefined, false, 12);
  const paid = L.activityLine(Object.assign({}, base, { fee: { about: "1466032", paid: "1465192" } }), Date.now(), "", undefined, false, 12);
  check("activityLine: app call fee", [about.amount, about.sub.includes("fee about 1,466,032"), about.sub.startsWith("about -1,000 VESTTEST"), paid.amount, paid.sign], ["", true, true, "1,465,192", "-"]);
}

// 0.21.8: after Pay from this, connected apps that weren't shared the new account are named.
{
  const L = await import("./qml/logic.mjs");
  const g = [{ app: "vesting_ui", accounts: ["Public/4gqT", "Private/E4nL"] }, { app: "chunktech", accounts: ["Public/7nKj"] }];
  const shown = (a) => a === "vesting_ui" ? "Vest" : a;
  check("appsKeepAccountsLine", [L.appsKeepAccountsLine(g, "Public/7nKj", shown), L.appsKeepAccountsLine(g, "Public/9zzz", shown), L.appsKeepAccountsLine([], "Public/7nKj", shown), L.appsKeepAccountsLine(g.slice(1), "7nKj", shown)],
    [" Connected apps keep the accounts you shared with them: Vest still pays from those. To change that, disconnect and connect again in the app.",
     " Connected apps keep the accounts you shared with them: Vest and chunktech still pay from those. To change that, disconnect and connect again in the app.", "", ""]);
}

// 0.21.8: the Names row's progress line knows the time: past due, it says step 2 is due.
{
  const L = await import("./qml/logic.mjs");
  const e = { name: "rfour", ready_at: 1000000 };
  const clock = () => "03:02";
  check("pendingRowSummary: due, then overdue", [L.pendingRowSummary(e, { clock, nowMs: 1000000 + 30000 }).line, L.pendingRowSummary(e, { clock, nowMs: 1000000 + 61000 }).line],
    ["Step 1 of 2 sent. Finishing at 03:02. Keep Names open.", "Step 1 of 2 sent. Step 2 goes out by itself: it waits for the network's next block, or for the wallet to finish something else. Keep Names open."]);
}

// 0.21.8: a reveal the network didn't answer is asked again soon, a refusal waits.
{
  const L = await import("./qml/logic.mjs");
  check("revealRetrySoon", ["could not reach the sequencer: it didn't answer within 15 s", "tls connection init failed: Resource temporarily unavailable (os error 35)", "async callMethod timed out", "the registry refused: commitment expired"].map(L.revealRetrySoon), [true, true, true, false]);
}

// 0.21.9: the Register panel starts at the paying account.
{
  const L = await import("./qml/logic.mjs");
  const w = [{ account: "Public/4J7b" }, { account: "Public/4gqT" }];
  check("payingIndex", [L.payingIndex(w, "Public/4gqT"), L.payingIndex(w, "4gqT"), L.payingIndex(w, "Public/zzz"), L.payingIndex([], "Public/4gqT"), L.payingIndex(w, "")], [1, 1, -1, -1, -1]);
}

// 0.21.10: a reveal with no landed commitment says Register again (no Retry), not "couldn't reach the network".
{
  const L = await import("./qml/logic.mjs");
  const nc = L.pendingRowSummary({ name: "rsix", failed: true, problem: "no registration of rsix has a commitment that landed on this network, so nothing was sent (only Register starts one)" }, {});
  const net = L.pendingRowSummary({ name: "rsix", failed: true, problem: "Could not reach the sequencer: it didn't answer within 15 s" }, {});
  check("pendingRowSummary: no commitment vs no network", [nc.canRetry, /Register it again/.test(nc.line), /network/.test(nc.line), net.canRetry, /couldn't reach the network/.test(net.line)], [false, true, false, true, true]);
}

// 0.21.10: a reveal the network didn't answer is not "Reveal refused".
{
  const L = await import("./qml/logic.mjs");
  const e = { kind: "name_reveal", chain: "lez", name: "rsix", state: "failed", charge: "fee", problem: "Could not reach the sequencer: it didn't answer within 15 s. Try again shortly.", at: 1 };
  const r = { kind: "name_reveal", chain: "lez", name: "rsix", state: "failed", charge: "fee", problem: "the registry refused it: commitment expired", at: 1 };
  check("activityLine: reveal timeout vs refusal", [L.activityLine(e, Date.now(), "", undefined, false, 12).title, L.activityLine(r, Date.now(), "", undefined, false, 12).title],
    ["Step 2 for rsix: no answer from the network", "Reveal refused for rsix"]);
}

// 0.21.11: a commit refused because the account's last change is still pending is asked again.
{
  const L = await import("./qml/logic.mjs");
  check("commitFailure: pending nonce retries", [L.commitFailure("nonce 65 is already pending", "", ""), L.commitFailure("Your account has another change waiting for its block (about a minute). Nothing more was sent: try again once it has landed", "", "")], ["retry", "retry"]);
}

// 0.21.12: a stopped CLI is a timeout for a reveal; such a try isn't shown as a red refusal.
{
  const L = await import("./qml/logic.mjs");
  check("revealRetrySoon: stopped CLI", L.revealRetrySoon("The names CLI took more than 20 s and was stopped. Open it to register again."), true);
  const e = { kind: "name_reveal", chain: "lez", name: "reight", state: "failed", charge: "fee", problem: "could not reach the sequencer: it didn't answer within 15 s", at: 1 };
  const line = L.activityLine(e, Date.now(), "", undefined, false, 12);
  check("activityLine: timed-out reveal state", [line.state, line.tone], ["No answer · tried again", "warn"]);
}

// 0.21.12: a reverted commit has its row.
{
  const L = await import("./qml/logic.mjs");
  const e = { kind: "name_commit", chain: "lez", name: "reight", state: "failed", from: "Public/4gqTipjNAXS9yS7HBzAHwDwNYK9zmShAFDnfuvdFxwND", problem: "x was included in block 9 but reverted", at: 1 };
  const line = L.activityLine(e, Date.now(), "", undefined, false, 12);
  check("activityLine: reverted commit", [line.title, /fee was charged/.test(line.sub)], ["Step 1 for reight reverted on chain", true]);
}

// 0.21.13: Make main says its fee before the press; a stopped commit call is looked for.
{
  const L = await import("./qml/logic.mjs");
  check("makeMainLabel", [L.makeMainLabel({ base_fee_exec: "8" }), L.makeMainLabel(null)], ["Make main (may cost about 416,000 LEZ)", "Make main (may cost a network fee)"]);
  check("commitFailure: a read that ran out before the send sent nothing", [
    L.commitFailure("could not reach the sequencer: it didn't answer within 92 s. Try again shortly; nothing was sent", "", ""),
    L.commitFailure("could not reach the sequencer: it didn't answer within 92 s. Try again shortly", "", "")], ["fail", "follow"]);
  check("the locked-name list has its own line", [L.listReadyLine(0), L.listReadyLine(42), L.unsentReason("No answer."), L.unsentReason("x; nothing was sent")],
    ["Checking the name against the list of locked names…", "Getting the list of locked names (about 61 MB, only the first time)… 42 s. Nothing is sent yet.", "No answer; nothing was sent", "x; nothing was sent"]);
  const main = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml: Register gets the list ready before the send is asked for", [
    main.includes("listReady(name, 0, function() { sendCommit(name, owner, term) })"),
    main.split('askLater("register_with_term"').length, main.split("sendCommit(name, owner, term)").length,
    main.includes('root.listGetting !== "" ? "Getting ready…" : "Sending step 1 of 2…"'),
  ], [true, 2, 3, true]);
  check("commitFailure: stopped CLI is followed", L.commitFailure("The names CLI took more than 20 s and was stopped.", "", ""), "follow");
}

// 0.21.14: a call's sheet shows the fee as tried with the chosen account.
{
  const L = await import("./qml/logic.mjs");
  const req = { kind: "call", fee: { about: "106408", at_most: "279297" }, fees: { "Public/B": { about: "341128", at_most: "571005" } } };
  check("feeForChosen", [L.feeForChosen(req, ["Public/B"]).at_most, L.feeForChosen(req, ["Public/A"]).at_most, L.feeForChosen(req, []).at_most], ["571005", "279297", "279297"]);
}

// 0.21.15 / 0.24.2: a commit not kept after two reads is "not-sent" only when its job has ended;
// with unknown job state it stays "waiting" until the 12-minute "lost" rule.
{
  const L = await import("./qml/logic.mjs");
  const f = { name: "rten", at: 1000 };
  check("commitFollowState: not-sent only when job ended",
    [
      L.commitFollowState(f, [], [], 1000 + 20000, 0, { state: "done" }),
      L.commitFollowState(f, [], [], 1000 + 60000, 0, { state: "done" }),
      L.commitFollowState(f, [], [], 1000 + 60000, 0, { state: "running" }),
      L.commitFollowState(f, [], [], 1000 + 60000),
      L.commitFollowState(f, [{ name: "rten" }], [], 1000 + 60000, 0, { state: "done" }),
    ],
    ["waiting", "not-sent", "waiting", "waiting", "found"]);
}

// 0.21.16: a Send from the account an upload pays from waits for the upload's next gap, and says so.
{
  const L = await import("./qml/logic.mjs");
  check("jobWaitNote: the module's note while a send waits for a batch's gap", [
    L.jobWaitNote({ state: "running", note: "Waiting for the batch to pause (up to a minute)…" }),
    L.jobWaitNote({ state: "running" }),
    L.jobWaitNote({ state: "done", note: "Waiting for the batch to pause (up to a minute)…" }),
    L.jobWaitNote(null),
  ], ["Waiting for the batch to pause (up to a minute)…", "", "", ""]);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml shows the note on the Send's line", [
    qml.includes("Logic.jobWaitNote(value)"),
    qml.includes('return boardJob.label + ": " + boardJob.note'),
  ], [true, true]);
}

// 0.21.17 (Jef: "we didnt fix this multiple wallet crap view"): empty accounts fold into one line.
{
  const L = await import("./qml/logic.mjs");
  const priv = (n, lez, tokens) => ({ account: "Private/P" + n, isPrivate: true, assets: [{ symbol: "LEZ", amount: lez }], canonical: tokens || [] });
  const rows = [priv(1, "0"), priv(2, "5,000"), priv(3, "0"), priv(4, "Not read yet"), priv(5, "0", [{ amount: "12" }]), priv(6, "0"), priv(7, "0"), priv(8, "0"), priv(9, "0"), priv(10, "0")];
  const v = L.privateNetShown(rows);
  check("privateNetShown: holding, unread and token-holding shown; the 7 empty left out", [v.shown.map((r) => r.account), v.empty],
    [["Private/P2", "Private/P4", "Private/P5"], 7]);
  check("privateNetShown none", L.privateNetShown([]), { shown: [], empty: 0 });
  const pub = (id, lez, found) => ({ account: "Public/" + id, found: found !== false, assets: found === false ? [] : [{ symbol: "LEZ", amount: lez }], canonical: [] });
  const pubs = [pub("MAIN", "0"), pub("RICH", "4,090,000,000"), pub("EMPTY", "0"), pub("NEW", "", false)];
  const pv = L.bridgeNetShown(pubs, false, [], "MAIN");
  check("bridgeNetShown: an empty public account is left out unless it is the main one", [pv.shown.map((r) => r.account), pv.empty], [["Public/MAIN", "Public/RICH"], 2]);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml: the balance list shows only accounts holding something (and the main one), no line for the rest", [
    qml.includes("bridgeNetView.shown.concat(privateNetView.shown)"),
    qml.includes("Logic.bridgeNetShown(bridgeNetBlocks, bridgeNetShowEmpty, receiveKeepAccounts, myPublic)"),
    qml.includes("empty private accounts"),
    qml.includes('"Nothing on this network for "'),
  ], [true, true, false, false]);
}

// Names 0.22: token-led Assets (Jef, 2026-12-11): one row per token held, no rows of 0, the lock
// says private (no "only this wallet sees it"), the profile's decimals give whole units.
{
  const L = await import("./qml/logic.mjs");
  const TK = "TKNAdef1111111111111111111111111111111111";
  const known = [{ symbol: "TKNA", name: "Token A", definition: TK, decimals: 18 }];
  const blocks = [
    { account: "Public/MAINaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", found: true, copyable: true, assets: [{ symbol: "LEZ", name: "Native", amount: "7,146,650,469" }],
      canonical: L.canonicalAssets([{ definition: TK, name: "TKNA", amount: "1500000000000000000" }]) },
    { account: "Public/PEPEbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", found: true, copyable: true, assets: [{ symbol: "LEZ", name: "Native", amount: "0" }],
      canonical: L.canonicalAssets([{ definition: "PEPEdef", name: "Pepe", amount: "420" }]) },
    { account: "Public/ZEROccccccccccccccccccccccccccccccccccc", found: true, copyable: true, assets: [{ symbol: "LEZ", name: "Native", amount: "0" }], canonical: [] },
    ...L.privateNetRows([{ kind: "private", account: "Private/PRIVdddddddddddddddddddddddddddddddddddd", balance: "1250000" }], []),
  ];
  const rows = L.assetRows(blocks, known, [], "Public/MAINaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
  check("assetRows: one row per token held, LEZ first (public, private), then by symbol; no 0 rows",
    rows.map((r) => [r.symbol, r.amount, r.priv]), [["LEZ", "7,146,650,469", false], ["LEZ", "1,250,000", true], ["Pepe", "420", false], ["TKNA", "1.5", false]]);
  check("assetRows: the token's own account, by short address; a private one can't be copied",
    [rows[3].short, rows[3].copyable, rows[1].copyable, rows[1].name, rows[3].name], ["MAINaaaa…aaaa", true, false, "Native", "Token A"]);
  check("assetRows: nothing held anywhere → the main account's LEZ row, so Receive still works",
    L.assetRows([blocks[2]], known, [], "Public/ZEROccccccccccccccccccccccccccccccccccc").map((r) => [r.symbol, r.amount]), [["LEZ", "0"]]);
  check("assetRows: an account kept in view (a receive coming) shows its LEZ row at 0",
    L.assetRows(blocks, known, ["ZEROccccccccccccccccccccccccccccccccccc"], "").filter((r) => r.account.includes("ZERO")).length, 1);
  check("amountHolds", ["0", "0.0", "", "1", "Not read yet", "0,000"].map(L.amountHolds), [false, false, false, true, true, false]);
  const q22 = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml: Assets is token-led (one row per token, lock with a Private tip, copy box, profile tokens)", [
    q22.includes("model: root.walletTab === \"assets\" && root.poolDetail === \"\" ? root.assetRowsShown : []"),
    q22.includes("Logic.assetRows(assetBlocks, knownTokens, receiveKeepAccounts, myPublic, wrappedNative, addedTokens, false, root.tokenHold)"),
    q22.includes("LockMark { visible: tokRow.modelData.priv }"),
    q22.includes('text: "Private"'),
    q22.includes('kind: "copy"'),
    q22.includes("knownTokens = Array.isArray(config.tokens) ? config.tokens : []"),
    q22.includes("only this wallet sees it"),
  ], [true, true, true, true, true, true, false]);
  const callChoices = [{ account: "Public/MAIN", granted: true }, { account: "Public/PEPE", granted: true }, { account: "Public/OTHER", granted: false }];
  check("preTicked: a call's preferred signer is ticked when the app was given it (0.22 prefer)", [
    L.preTicked({ kind: "call", choices: callChoices, account_hint: "Public/PEPE" }, false, ""),
    L.preTicked({ kind: "call", choices: callChoices, account_hint: "Public/OTHER" }, false, ""),
    L.preTicked({ kind: "call", choices: callChoices }, false, ""),
  ], [["Public/PEPE"], [], []]);
  check("tokenAmountShown: whole units and symbol for a profile token, else base units and its name", [
    L.tokenAmountShown(known, TK, "1500000000000000000", "TKNA"), L.tokenAmountShown(known, "PEPEdef", "420", "Pepe"), L.tokenAmountShown(null, TK, "1000", "TKNA")],
    ["1.5 TKNA", "420 Pepe", "1,000 TKNA"]);
  check("activityTokenMoves with the profile's tokens", L.activityTokenMoves([{ token: "TKNA", definition: TK, change: "-250000000000000000", about: false }], known), "-0.25 TKNA");
  check("private LEZ is plain Native: the lock says private",
    L.privateNetRows([{ kind: "private", account: "Private/X", balance: "1" }], [])[0].assets[0].name, "Native");
}

// 0.22 Swap screen helpers.
{
  const L = await import("./qml/logic.mjs");
  const known = [{ symbol: "TKNA", definition: "DA", decimals: 18 }, { symbol: "TKNB", definition: "DB", decimals: 18 }];
  const rows = [
    { account: "Public/A1", definition: "DA", symbol: "TKNA", amount: "1.5", canonical: true, priv: false, short: "A1" },
    { account: "Private/P1", definition: "DA", symbol: "TKNA", amount: "3", canonical: true, priv: true },
    { account: "Public/W1", definition: "DA", symbol: "TKNA", amount: "3", canonical: true, watched: true },
    { account: "Public/B1", definition: "DB", symbol: "TKNB", amount: "0", canonical: true },
    { account: "Public/X1", definition: "DX", symbol: "PEPE", amount: "9", canonical: true },
    { account: "Public/L1", definition: "", symbol: "LEZ", amount: "9", lez: true },
  ];
  check("swapFromRows: own public profile tokens that hold something", L.swapFromRows(rows, known).map((r) => r.account), ["Public/A1"]);
  check("swapToTokens: the profile's less the paid one", L.swapToTokens(known, "DA").map((t) => t.symbol), ["TKNB"]);
  check("swapOutputAccount: an account set up for it, even at 0", L.swapOutputAccount(rows, "DB", "Public/A1"), "Public/B1");
  check("swapOutputAccount: an added token's empty account (not an Assets row)", L.swapOutputAccount(rows, "DC", "Public/A1", [{ definition: "DC", account: "C1" }, { definition: "DC", account: "Public/OLD", older: true }]), "Public/C1");
  check("swapOutputAccount: real assetRows leave out an empty account; the added list finds it", L.swapOutputAccount(L.assetRows([], known, [], ""), "DB", "Public/A1", [{ definition: "DB", account: "Public/B9" }]), "Public/B9");
  check("swapOutputAccount: none, so the tool makes one", L.swapOutputAccount(rows, "DC", "Public/A1"), "");
  check("swapQuoteLines", L.swapQuoteLines({ pay_shown: "1 TKNA", get_shown: "2 TKNB", min_shown: "1.98 TKNB", fee_shown: "0.003 TKNA", impact_shown: "0.12%", slippage_shown: "1%" }).map((l) => l.value),
    ["1 TKNA", "2 TKNB", "1.98 TKNB (1% price move allowed)", "0.003 TKNA", "0.12%"]);
  check("activityLine swap", (({ title, sub, sign }) => ({ title, sub, sign }))(L.activityLine({ kind: "swap", chain: "lez", from: "Public/A1", amount: "1 TKNA", least: "1.98 TKNB", state: "in_block", at: 1000 }, 2000)),
    { title: "Swapped 1 TKNA", sub: "on LEZ 0.3, for at least 1.98 TKNB", sign: "" });
  {
    // Tokens sent to a never-funded account wait at its receive address: the account shows, as a "received" row.
    const read = { accounts: [{ account: "Public/NEW1", found: false, native: "0", tokens: [], other_tokens: 0,
      canonical: [{ program: "P", older: false, definition: "DA", name: "Token A", decimals: 0, amount: "2000000000000000000", ata: "Public/ATA1" }] }], tokens: [] };
    const blocks = L.bridgeNetRows(read, ["Public/NEW1"]);
    const shown = L.bridgeNetShown(blocks, false, [], "Public/MAIN").shown;
    const rows = L.assetRows(shown, known, [], "Public/MAIN");
    check("received tokens at a never-funded account's receive address", rows.map((r) => [r.symbol, r.amount, r.ata, r.name]), [["TKNA", "2", "Public/ATA1", "Token DA · received"]]);
    check("swapFromRows: another account's receive address isn't payable yet", L.swapFromRows(rows, known, "Public/MAIN"), []);
    check("swapFromRows: the main account's receive address is", L.swapFromRows(rows, known, "Public/NEW1").map((r) => r.ata), ["Public/ATA1"]);
  }
  check("wholeAmountProblem", [L.wholeAmountProblem("1.5", 18), L.wholeAmountProblem("1,000", 2), L.wholeAmountProblem("0", 2), L.wholeAmountProblem("1.234", 2), L.wholeAmountProblem("", 2), L.wholeAmountProblem("1e3", 2), L.wholeAmountProblem(".", 2)],
    ["", "", "The amount must be more than 0.", "This token has 2 decimal places at most.", "Type an amount.", "An amount is written in digits, like 1.5.", "An amount is written in digits, like 1.5."]);
  check("activityLine token_send in whole units for a profile token", L.activityLine({ kind: "token_send", chain: "lez", to: "Public/X", amount: "1500000000000000000", token: "DA", state: "in_block", at: 1000 }, 2000, "", undefined, false, 12, known).amount, "1.5 TKNA");
  check("swapQuoteLines null", L.swapQuoteLines(null), []);
  check("swapQuoteLines missing pool", L.swapQuoteLines({ pool_exists: false, pay_shown: "1 TKNA" }), []);
}

// 0.23 Step 8: Swap offers profile tokens + added tokens, pool-missing message, unknown decimals.
{
  const L = await import("./qml/logic.mjs");
  const known = [
    { symbol: "TKNA", name: "Token A", definition: "DA", decimals: 18 },
    { symbol: "TKNB", name: "Token B", definition: "DB", decimals: 18 },
  ];
  const added = [
    // Duplicate of profile token DA: must not be duplicated, profile symbol/decimals must win.
    { definition: "DA", name: "Token A Added", account: "Public/A1", state: "ready", older: false },
    // Same added token DC on two accounts: must appear once in the swap token list.
    { definition: "DC", name: "Acorn", account: "Public/C1", state: "ready", older: false },
    { definition: "DC", name: "Acorn", account: "Public/C2", state: "ready", older: false },
    // Added token with null name: falls back to on-chain definition name already read for Assets.
    { definition: "DD", name: null, account: "Public/D1", state: "ready", older: false },
    // Older (legacy) token program entry: must be ignored for AMM swaps.
    { definition: "DOLD", name: "LegacyTok", account: "Public/OLD", state: "ready", older: true },
  ];
  const rows = [
    { account: "Public/A1", definition: "DA", symbol: "TKNA", amount: "1.5", canonical: true, priv: false, short: "A1" },
    { account: "Public/C1", definition: "DC", symbol: "Acorn", amount: "420", canonical: true, priv: false, short: "C1" },
    { account: "Public/D1", definition: "DD", symbol: "Mint", amount: "900", canonical: true, priv: false, short: "D1" },
    { account: "Public/OLD", definition: "DOLD", symbol: "LegacyTok", amount: "50", canonical: true, priv: false, older: true, short: "OLD" },
  ];

  const merged = L.swapTokens(known, added, rows);
  check("swapTokens: profile + added each once, no duplicate with profile, no legacy",
    merged.map((t) => [t.definition, t.symbol, t.decimals]),
    [["DA", "TKNA", 18], ["DB", "TKNB", 18], ["DC", "Acorn", null], ["DD", "Mint", null]]);
  check("swapTokens: idempotent when re-passed",
    L.swapTokens(merged).map((t) => [t.definition, t.symbol, t.decimals]),
    [["DA", "TKNA", 18], ["DB", "TKNB", 18], ["DC", "Acorn", null], ["DD", "Mint", null]]);

  const fromRows = L.swapFromRows(rows, merged, "Public/A1");
  check("swapFromRows: includes profile and added tokens held publicly, skips legacy",
    fromRows.map((r) => [r.account, r.symbol, r.decimals]),
    [["Public/A1", "TKNA", 18], ["Public/C1", "Acorn", null], ["Public/D1", "Mint", null]]);
  check("swapFromLabel: shows amount and symbol without 'base units of'",
    fromRows.slice(0, 2).map(L.swapFromLabel),
    ["1.5 TKNA · A1", "420 Acorn · C1"]);

  check("swapToTokens: added token offered once, no duplicate with profile, excludes paid token",
    L.swapToTokens(merged, "DC").map((t) => t.symbol),
    ["TKNA", "TKNB", "Mint"]);
  check("swapToTokens: passing (known, from, added) directly also deduplicates",
    L.swapToTokens(known, "DA", added).map((t) => t.definition),
    ["DB", "DC", "DD"]);

  const tokA = merged[0]; // TKNA (18)
  const tokB = merged[1]; // TKNB (18)
  const tokC = merged[2]; // Acorn (null)
  const tokD = merged[3]; // Mint (null)

  check("swapNoPoolMessage: plain wording",
    L.swapNoPoolMessage(tokC, tokA),
    "There's no pool for Acorn and TKNA yet.");
  check("swapProblemMessage: translates missing-pool errors and keeps others", [
    L.swapProblemMessage("no AMM pool exists for DC / DA under config CFG (pool P)", tokC, tokA),
    L.swapProblemMessage("There's no pool for DC and DA yet.", tokC, tokA),
    L.swapProblemMessage("pool 9xQ… has zero liquidity", tokC, tokA),
  ], [
    "There's no pool for Acorn and TKNA yet.",
    "There's no pool for Acorn and TKNA yet.",
    "pool 9xQ… has zero liquidity",
  ]);

  check("unknown decimals: amount hint never pretends whole tokens", [
    L.swapAmountHint(tokA),
    L.swapAmountHint(tokC),
  ], [
    "Amount to pay, in whole tokens (like 1.5)",
    "Amount to pay, in base units (like 1000)",
  ]);
  check("unknown decimals: note states plainly when decimals aren't known", [
    L.swapDecimalsNote(tokA, tokB),
    L.swapDecimalsNote(tokC, tokA),
    L.swapDecimalsNote(tokA, tokD),
    L.swapDecimalsNote(tokC, tokD),
  ], [
    "",
    "Decimals aren't known for Acorn, so the amount you pay is in base units.",
    "Decimals aren't known for Mint, so the amount you get is shown in base units.",
    "Decimals aren't known for Acorn or Mint, so amounts are shown in base units.",
  ]);
  check("unknown decimals: swapAmountProblem accepts integer base units and refuses fractional input", [
    L.swapAmountProblem("1,500", tokC),
    L.swapAmountProblem("1.5", tokC),
    L.swapAmountProblem("0", tokC),
    L.swapAmountProblem("1.5", tokA),
  ], [
    "",
    "Enter a whole number of base units: Acorn's decimals aren't known.",
    "The amount must be more than 0.",
    "",
  ]);

  const qmlSwap = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml: Swap merges profile + added tokens, formats unknown decimals, and handles missing pools", [
    qmlSwap.includes("Logic.swapTokens(knownTokens, addedTokens, assetRowsShown, wrappedNative)"),
    qmlSwap.includes("Logic.swapFromRows(assetRowsShown, swapKnownTokens, myPublic, addedTokens, wrappedNative)"),
    qmlSwap.includes("Logic.swapToTokens(swapKnownTokens, swapFromDef, addedTokens, wrappedNative)"),
    qmlSwap.includes("Logic.swapFromLabelWithLns(swapFromRow.modelData, root.tokenLnsMap)"),
    qmlSwap.includes("Logic.swapDecimalsNote(swapFromToken, swapToToken)"),
    qmlSwap.includes("Logic.swapAmountHint(root.swapFromToken)"),
    qmlSwap.includes("Logic.swapProblemMessage("),
  ], [true, true, true, true, true, true, true]);
}

// 0.23 Step 9: Swap LEZ <-> wLEZ (1:1 wrap/unwrap) + look-alike token name warnings.
{
  const L = await import("./qml/logic.mjs");
  const known = [
    { symbol: "TKNA", name: "Token A", definition: "DA", decimals: 18 },
    { symbol: "TKNB", name: "Token B", definition: "DB", decimals: 18 },
  ];
  const wrapped = { program: "WLEZprog11111111111111111111111111111111111", definition: "DWLEZ", symbol: "wLEZ" };
  const emptyWrapped = { program: "", definition: "", symbol: "wLEZ" };
  const added = [
    { definition: "DFAKEWLEZ", name: "wLEZ", account: "Public/F1", state: "ready", older: false },
    { definition: "DFAKETKNA", name: "token a", account: "Public/F2", state: "ready", older: false },
    { definition: "DJEF", name: "Acorn", account: "Public/J1", state: "ready", older: false },
  ];
  const rows = [
    { account: "Public/MAIN", definition: "", symbol: "LEZ", amount: "25", lez: true, canonical: false, priv: false, short: "MAIN" },
    { account: "Public/W1", definition: "DWLEZ", symbol: "wLEZ", amount: "10", lez: false, canonical: true, priv: false, short: "W1" },
    { account: "Public/F1", definition: "DFAKEWLEZ", symbol: "wLEZ", amount: "99", lez: false, canonical: true, priv: false, short: "F1" },
    { account: "Public/A1", definition: "DA", symbol: "TKNA", amount: "1.5", lez: false, canonical: true, priv: false, short: "A1" },
  ];

  // Pair shown ONLY when profile has an active wrapped_native entry.
  check("wrappedNativeActive: requires both program and definition", [
    L.wrappedNativeActive(null),
    L.wrappedNativeActive(emptyWrapped),
    L.wrappedNativeActive({ program: "P", definition: "", symbol: "wLEZ" }),
    L.wrappedNativeActive(wrapped),
  ], [false, false, false, true]);

  check("swapFromRows without wrapped_native: native LEZ is NOT offered",
    L.swapFromRows(rows, known, "Public/MAIN", added, null).some((r) => r.definition === L.NATIVE_LEZ),
    false);
  check("swapFromRows with empty wrapped_native: native LEZ is NOT offered",
    L.swapFromRows(rows, known, "Public/MAIN", added, emptyWrapped).some((r) => r.definition === L.NATIVE_LEZ),
    false);
  const fromWith = L.swapFromRows(rows, known, "Public/MAIN", added, wrapped);
  check("swapFromRows with wrapped_native: native LEZ IS offered and look-alike carries warning",
    fromWith.map((r) => [r.definition, r.symbol, r.lookalikeWarning]),
    [
      ["LEZ", "LEZ", ""],
      ["DWLEZ", "wLEZ", ""],
      ["DFAKEWLEZ", "wLEZ", "Not the wLEZ in this network's list. Check its address."],
      ["DA", "TKNA", ""],
    ]);

  // LEZ appears in "Get" ONLY when paying with the profile's real wrapped_native definition.
  // Paying with LEZ (0.23.2): wrapped_native first, then the pool's tokens marked viaWrap (wrap
  // first), never a look-alike.
  check("swapToTokens from LEZ: wrapped_native, then pool tokens via a wrap, no look-alikes",
    L.swapToTokens(known, L.NATIVE_LEZ, added, wrapped).map((t) => [t.definition, t.symbol, !!t.viaWrap]),
    [["DWLEZ", "wLEZ", false], ["DA", "TKNA", true], ["DB", "TKNB", true], ["DJEF", "Acorn", true]]);
  const flipRows = [
    { account: "Public/OTHER", definition: "DWLEZ", symbol: "wLEZ", amount: "5" },
    { account: "Public/MAIN", definition: "LEZ", symbol: "LEZ", amount: "9" },
    { account: "Public/MAIN", definition: "DWLEZ", symbol: "wLEZ", amount: "7" },
  ];
  // Names 0.23.3: pools.
  const poolW = { program: "P", definition: "DWLEZ", symbol: "wLEZ" }
  const pairs = L.poolPairs({ pools: [{ a: "DWLEZ", b: "DA" }] })
  check("poolKey is order-free; poolPairs is null until read", [L.poolKey("b", "a") === L.poolKey("a", "b"), L.poolPairs(null), !!pairs[L.poolKey("DA", "DWLEZ")]], [true, null, true])
  check("swapToWithPools: Get keeps pool tokens and the 1:1 steps, hides tokens with no pool", [
    L.swapToWithPools([{ definition: "DWLEZ" }, { definition: "DA" }, { definition: "DB" }], "LEZ", pairs, poolW).map(t => t.definition),
    L.swapToWithPools([{ definition: "LEZ", native: true }, { definition: "DA" }, { definition: "DB" }], "DWLEZ", pairs, poolW).map(t => t.definition),
    L.swapToWithPools([{ definition: "DWLEZ" }, { definition: "DB" }], "DA", pairs, poolW).map(t => t.definition),
    L.swapToWithPools([{ definition: "DB" }], "DA", null, poolW).map(t => t.definition)],
    [["DWLEZ", "DA"], ["LEZ", "DA"], ["DWLEZ"], ["DB"]])
  check("poolAccountFor: the account holding most, never the receive address", [
    L.poolAccountFor([{ account: "Public/X", definition: "DA", amount: "5", ata: "" }, { account: "Public/Y", definition: "DA", amount: "9", ata: "" }, { account: "Public/M", definition: "DA", amount: "99", ata: "Public/ATA" }], "DA"),
    L.poolAccountFor([], "DA")], ["Public/Y", ""])
  check("poolStartPrice and poolRowText", [L.poolStartPrice("10,000", "20000", "TKNA", "wLEZ"), L.poolStartPrice("", "1", "a", "b"),
    L.poolRowText({ a: "DA", b: "DWLEZ", reserve_a: "10000000000000000000000", reserve_b: "10000", lp_supply: "10000000000000", lp_held: "4999999999500" },
      [{ definition: "DA", symbol: "TKNA", decimals: 18 }, { definition: "DWLEZ", symbol: "wLEZ", decimals: 0 }])],
    ["1 TKNA = 2 wLEZ", "", "TKNA / wLEZ · 10,000 TKNA and 10,000 wLEZ · yours 50.00%"])
  check("poolPlanLines: create shows deposits, price, LP and fee; remove shows what comes back", [
    L.poolPlanLines({ name_a: "TKNA", name_b: "wLEZ", shown_a: "10,000 TKNA", shown_b: "10,000 wLEZ", lp_yours: "9000", lp_locked: "1000", swap_fee_bps: "30", from_receive_a: "0", from_receive_b: "5" }, "create", "TKNA", "wLEZ", "10000", "10000").map(l => l.label),
    L.poolPlanLines({ name_a: "TKNA", name_b: "wLEZ", lp: "500", lp_held: "9000", shown_a: "1 TKNA", shown_b: "1 wLEZ" }, "remove", "TKNA", "wLEZ", "", "").map(l => l.value)],
    [["Pool", "You put in", "Starting price", "You get", "Swap fee", "First"], ["TKNA / wLEZ", "500 of your 9,000 TKNAWLEZ", "about 1 TKNA and 1 wLEZ"]])
  check("poolProblemMessage: the tool's sentence without the plumbing", [
    L.poolProblemMessage("Error: refused: Failed to execute program: Guest panicked: recipient has no token holding"),
    L.poolProblemMessage("a TKNA/wLEZ pool exists already: add to it instead (names swap add)")],
    ["The network refused it: recipient has no token holding", "a TKNA/wLEZ pool exists already. Use Add in the list above."])
  {
    const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8")
    check("Main.qml: Pools panel wired (list, check, send, job poll, Get filtered by pools)", [
      qml.includes('askLater("cli_pools"'), qml.includes('askLater("cli_pool_check"'), qml.includes('askLater("cli_pool",'),
      qml.includes("root.poolCheckJob()"), qml.includes("Logic.swapToWithPools(")], [true, true, true, true, true])
  }
  check("swapFlipRow: the main account's holding of the Get token, else another, else null", [
    L.swapFlipRow(flipRows, "DWLEZ", "Public/MAIN").amount, L.swapFlipRow(flipRows.slice(0, 2), "DWLEZ", "MAIN").amount,
    L.swapFlipRow(flipRows, "DA", "Public/MAIN"), L.swapFlipRow(flipRows, "", "Public/MAIN")], ["7", "5", null, null]);
  check("swapToTokens from LEZ without wrapped_native: empty",
    L.swapToTokens(known, L.NATIVE_LEZ, added, null),
    []);
  check("swapToTokens from real wLEZ: includes LEZ (for unwrap) plus AMM tokens",
    L.swapToTokens(known, "DWLEZ", added, wrapped).map((t) => t.definition),
    ["LEZ", "DA", "DB", "DFAKEWLEZ", "DFAKETKNA", "DJEF"]);
  check("swapToTokens from TKNA: NEVER includes LEZ",
    L.swapToTokens(known, "DA", added, wrapped).some((t) => t.definition === L.NATIVE_LEZ),
    false);
  check("swapToTokens from look-alike wLEZ: NEVER includes LEZ",
    L.swapToTokens(known, "DFAKEWLEZ", added, wrapped).some((t) => t.definition === L.NATIVE_LEZ),
    false);

  // Wrap / Unwrap mode and exact 1:1 quote wording.
  check("swapWrapMode: only profile wrapped_native <-> LEZ, never a look-alike", [
    L.swapWrapMode("LEZ", "DWLEZ", wrapped),
    L.swapWrapMode("DWLEZ", "LEZ", wrapped),
    L.swapWrapMode("LEZ", "DFAKEWLEZ", wrapped),
    L.swapWrapMode("DFAKEWLEZ", "LEZ", wrapped),
    L.swapWrapMode("LEZ", "DWLEZ", emptyWrapped),
  ], ["wrap", "unwrap", "", "", ""]);

  const wrapQ = L.swapWrapQuote("LEZ", "DWLEZ", "5", wrapped);
  check("swapWrapQuote (wrap): exact 1:1 with plain wording and no pool/slippage/min-out", [
    wrapQ.headline,
    wrapQ.pay_shown,
    wrapQ.get_shown,
    wrapQ.amount,
    wrapQ.amount_out,
    L.swapQuoteLines(wrapQ),
  ], [
    "Wrap 5 LEZ into 5 wLEZ",
    "5 LEZ",
    "5 wLEZ",
    "5",
    "5",
    [
      { label: "You pay", value: "5 LEZ" },
      { label: "You get", value: "5 wLEZ" },
      { label: "Rate", value: "1:1 (exact)" },
      { label: "Fee", value: "None (network fee only)" },
    ],
  ]);

  const unwrapQ = L.swapWrapQuote("DWLEZ", "LEZ", "5", wrapped);
  check("swapWrapQuote (unwrap): exact 1:1 with plain wording", [
    unwrapQ.headline,
    unwrapQ.pay_shown,
    unwrapQ.get_shown,
    L.swapQuoteLines(unwrapQ).map((l) => l.label),
  ], [
    "Unwrap 5 wLEZ into 5 LEZ",
    "5 wLEZ",
    "5 LEZ",
    ["You pay", "You get", "Rate", "Fee"],
  ]);

  // Look-alike warnings across Assets, added tokens, Swap, and helper.
  check("tokenLookalikeWarning: case-insensitive match on wrapped_native, profile symbol, and profile name; never on real definitions", [
    L.tokenLookalikeWarning("DWLEZ", "wLEZ", known, wrapped),
    L.tokenLookalikeWarning("DA", "TKNA", known, wrapped),
    L.tokenLookalikeWarning("DFAKEWLEZ", "wLEZ", known, wrapped),
    L.tokenLookalikeWarning("DFAKEWLEZ", "Wlez", known, wrapped),
    L.tokenLookalikeWarning("DFAKETKNA", "tkna", known, wrapped),
    L.tokenLookalikeWarning("DFAKETKNA", "Token A", known, wrapped),
    L.tokenLookalikeWarning("DJEF", "Acorn", known, wrapped),
  ], [
    "",
    "",
    "Not the wLEZ in this network's list. Check its address.",
    "Not the wLEZ in this network's list. Check its address.",
    "Not the TKNA in this network's list. Check its address.",
    "Not the TKNA in this network's list. Check its address.",
    "",
  ]);

  const blocks = [
    {
      account: "Public/MAIN",
      found: true,
      assets: [{ symbol: "LEZ", name: "Native", amount: "25" }],
      canonical: [],
    },
    {
      account: "Public/F1",
      found: true,
      assets: [{ symbol: "LEZ", name: "Native", amount: "0" }],
      canonical: [{ definition: "DFAKEWLEZ", symbol: "wLEZ", name: "Token DFAKE", amount: "99", base: "99", older: false }],
    },
    {
      account: "Public/W1",
      found: true,
      assets: [{ symbol: "LEZ", name: "Native", amount: "0" }],
      canonical: [{ definition: "DWLEZ", symbol: "wLEZ", name: "Token DWLEZ", amount: "10", base: "10", older: false }],
    },
  ];
  const aRows = L.assetRows(blocks, known, [], "Public/MAIN", wrapped);
  const fakeAsset = aRows.find((r) => r.definition === "DFAKEWLEZ");
  const realAsset = aRows.find((r) => r.definition === "DWLEZ");
  check("assetRows: fake wLEZ gets look-alike warning and is not wrappedNative; real wLEZ gets no warning", [
    fakeAsset.lookalikeWarning,
    fakeAsset.wrappedNative,
    realAsset.lookalikeWarning,
    realAsset.wrappedNative,
  ], [
    "Not the wLEZ in this network's list. Check its address.",
    false,
    "",
    true,
  ]);
  // 0.23.1 (Jef: "the 2nd account being named LEZ but being for wLEZ is annoying and confusing";
  // "dont say you added. move all the other shit to a settings gear icon per coin"): an added
  // token is a row of the list at 0 too, and its account's own LEZ is the row's `fee`, not a
  // second "LEZ" row. A token still being set up, with no account block yet, has its row too.
  {
    const hold = "HOLDwlez1111111111111111111111111111111111";
    const fresh = "FRESHtok111111111111111111111111111111111";
    const withHold = [
      { account: "Public/MAIN", found: true, assets: [{ symbol: "LEZ", name: "Native", amount: "12,136,883,363" }], canonical: [] },
      { account: "Public/" + hold, found: true, assets: [{ symbol: "LEZ", name: "Native", amount: "5,764,715" }], canonical: [] },
    ];
    const addedTwo = [
      { definition: "DWLEZ", name: "wLEZ", account: "Public/" + hold, state: "ready" },
      { definition: "DJEF", name: "JEF", account: "Public/" + fresh, state: "setting_up" },
    ];
    const r = L.assetRows(withHold, known, [], "Public/MAIN", wrapped, addedTwo);
    check("assetRows (0.23.1): no LEZ row for an added token's account; its LEZ is the token row's fee",
      r.map((x) => [x.symbol, x.amount, x.added, x.fee, x.addedState]),
      [["LEZ", "12,136,883,363", false, "", ""], ["JEF", "0", true, "", "setting_up"], ["wLEZ", "0", true, "5,764,715", "ready"]]);
    check("assetRows (0.23.1): without the added list, nothing changes",
      L.assetRows(withHold, known, [], "Public/MAIN", wrapped).map((x) => [x.symbol, x.account]),
      [["LEZ", "Public/MAIN"], ["LEZ", "Public/" + hold]]);
    const held = [withHold[0], { ...withHold[1], canonical: [{ definition: "DWLEZ", symbol: "wLEZ", name: "Token DWLEZ", amount: "69420000", base: "69420000", older: false }] }];
    check("assetRows (0.23.1): a held added token keeps its one row, marked added, fee on it",
      L.assetRows(held, known, [], "Public/MAIN", wrapped, addedTwo.slice(0, 1)).map((x) => [x.symbol, x.amount, x.added, x.fee]),
      [["LEZ", "12,136,883,363", false, ""], ["wLEZ", "69,420,000", true, "5,764,715"]]);
    check("appLabel (0.23.1): the wallet's own requests say Names Wallet", [L.appLabel("names_ui"), L.appLabel("vesting_ui")], ["Names Wallet", "vesting_ui"]);
  }
  const addedView = L.addedTokenRows(added, blocks, known, wrapped);
  check("addedTokenRows: carries look-alike warnings for fake wLEZ and fake Token A, clean for Acorn",
    addedView.map((r) => [r.definition, r.lookalikeWarning]),
    [
      ["DFAKEWLEZ", "Not the wLEZ in this network's list. Check its address."],
      ["DFAKETKNA", "Not the TKNA in this network's list. Check its address."],
      ["DJEF", ""],
    ]);

  // callFeeShortfall respects fee_payer (Unwrap pays gas from main account, not 0-LEZ holding).
  const unwrapReq = {
    kind: "call",
    own: "unwrap",
    fee_payer: "Public/MAIN",
    instruction_len: 81,
    fee: { about: "1000", at_most: "2000", spent: "0", payer: "Public/MAIN", balance: "25000", covered: true },
  };
  check("callFeeShortfall: respects explicit fee_payer for Unwrap",
    L.callFeeShortfall(unwrapReq, ["Public/W1"], null, "0.4", null, null, null),
    null);

  const qml9 = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml Step 9: wrappedNative config, wrap approval sheet, look-alike warnings everywhere", [
    qml9.includes("wrappedNative = config.wrapped_native"),
    qml9.includes('label.kind === "wrapped_native"'),
    qml9.includes("Asked here, in Names Wallet (Swap). "),
    qml9.includes("Logic.tokenLookalikeWarning("),
    qml9.includes("tokRow.modelData.lookalikeWarning"),
    qml9.includes("swapFromRow.modelData.lookalikeWarning"),
    qml9.includes("root.swapLookalikeLine"),
    qml9.includes("root.appTokenLookalike("),
  ], [true, true, true, true, true, true, true, true]);
}
// ── Step 10 (Names 0.23): LNS-named tokens (`token` text entry) ──
{
  const L = await import("./qml/logic.mjs");
  const defA = "PEPEdef1111111111111111111111111111111111";
  const defB = "MINTdef2222222222222222222222222222222222";
  const defC = "ACRNdef3333333333333333333333333333333333";

  check("lnsTokenNameValid: normalises bare, @, lns:, lns://, .lez, and subnames; rejects invalid", [
    L.lnsTokenNameValid("mint"),
    L.lnsTokenNameValid("@Mint"),
    L.lnsTokenNameValid("lns:mint"),
    L.lnsTokenNameValid("lns://Mint.LEZ"),
    L.lnsTokenNameValid("tok.alice"),
    L.lnsTokenNameValid("bad--name"),
    L.lnsTokenNameValid("a.b.c"),
    L.lnsTokenNameValid("-lead"),
    L.lnsTokenNameValid(""),
  ], [
    "mint",
    "mint",
    "mint",
    "mint",
    "tok.alice",
    "",
    "",
    "",
    "",
  ]);

  check("tokenLnsLabel: shown ONLY on a verified current-program match", [
    L.tokenLnsLabel({ definition: defA, lns_name: "mint", lns_verified: true, older: false }, defA),
    L.tokenLnsLabel({ definition: defA, lns_name: "mint", lns_verified: true, lns_definition: defA }, defA),
    L.tokenLnsLabel({ definition: defA, lns_name: "mint", lns_verified: true, lns_definition: defB }, defA),
    L.tokenLnsLabel({ definition: defA, lns_name: "mint", lns_verified: false }, defA),
    L.tokenLnsLabel({ definition: defA, lns_name: "mint" }, defA),
    L.tokenLnsLabel({ definition: defA, lns_name: "mint", lns_verified: true, older: true }, defA),
    L.tokenLnsLabel({ definition: defA, lns_name: "mint", lns_verified: true }, defB),
    L.tokenLnsLabel({ definition: defA }, defA),
  ], [
    "lns:mint",
    "lns:mint",
    "",
    "",
    "",
    "",
    "",
    "",
  ]);

  const lnsMap = L.tokenLnsLabels([
    { definition: defA, name: "Mint", account: "Public/A", lns_name: "mint", lns_verified: true, older: false },
    { definition: defB, name: "Copy", account: "Public/B", lns_name: "mint", lns_verified: false, older: false },
    { definition: defC, name: "Old", account: "Public/C", lns_name: "oldtok", lns_verified: true, older: true },
  ]);
  check("tokenLnsLabels: maps only verified current-program tokens", lnsMap, { [defA]: "lns:mint" });

  check("addTokenResolvedLine: direct LNS name, 1-hop forward shown, raw address empty", [
    L.addTokenResolvedLine({ definition: defA, lns_name: "mint", lns_verified: true, forwarded_from: null }),
    L.addTokenResolvedLine({ definition: defA, lns_name: "mint", lns_verified: true, forwarded_from: "oldmint" }),
    L.addTokenResolvedLine({ definition: defA, lns_name: null, lns_verified: false, forwarded_from: null }),
    L.addTokenResolvedLine({ definition: defA, lns_name: "mint", lns_verified: false, forwarded_from: null }),
  ], [
    "mint → " + L.idShort(defA),
    "oldmint → mint → " + L.idShort(defA) + " (forwarded from oldmint)",
    "",
    "",
  ]);

  check("swapFromLabelWithLns: appends verified lns label next to symbol only on a match", [
    L.swapFromLabelWithLns({ definition: defA, symbol: "Mint", amount: "100", short: "7wx3U…LznR", decimals: null, ata: "" }, lnsMap),
    L.swapFromLabelWithLns({ definition: defB, symbol: "Copy", amount: "100", short: "7wx3U…LznR", decimals: null, ata: "" }, lnsMap),
  ], [
    "100 Mint (lns:mint) · 7wx3U…LznR",
    "100 Copy · 7wx3U…LznR",
  ]);

  check("tokenTransferFact & tokenAmountShownWithLns: show verified lns label only on match", [
    L.tokenTransferFact({ asset: defA, token_name: "Mint" }, lnsMap),
    L.tokenTransferFact({ asset: defB, token_name: "Copy", token_lns: "lns:copy" }, lnsMap),
    L.tokenTransferFact({ asset: defB, token_name: "Copy" }, lnsMap),
    L.tokenAmountShownWithLns([], defA, "500", "Mint", L.tokenLnsForRequest({ asset: defA }, lnsMap)),
    L.tokenAmountShownWithLns([], defB, "500", "Copy", L.tokenLnsForRequest({ asset: defB }, lnsMap)),
  ], [
    "Mint · lns:mint (not LEZ)",
    "Copy · lns:copy (not LEZ)",
    "Copy (named by its maker; not LEZ)",
    "500 Mint (lns:mint)",
    "500 Copy",
  ]);

  const qmlLns = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml: wires LNS token resolution and verified lns:<name> labels in Assets, Swap, Add a token, and approval sheets", [
    qmlLns.includes("Logic.tokenLnsLabels(addedTokens)"),
    qmlLns.includes("Logic.addTokenResolvedLine(root.tokAddInfo)"),
    qmlLns.includes("Logic.swapFromLabelWithLns(swapFromRow.modelData, root.tokenLnsMap)"),
    qmlLns.includes("Logic.tokenTransferFact(sheetBody.request, root.tokenLnsMap)"),
    qmlLns.includes("Logic.tokenAmountShownWithLns("),
    qmlLns.includes("root.tokenLnsFor(tokRow.modelData.definition)"),
    qmlLns.includes("root.tokenLnsFor(swapToChip.modelData.definition)"),
  ], [true, true, true, true, true, true, true]);
}

// 0.23.5: a pool send carries the checked plan's agreed values (never recomputed at send time).
{ const L = await import("./qml/logic.mjs");
check("poolAgreedText: add and remove carry the plan; bad or missing values ask for a new check", [
  L.poolAgreedText({ agreed: { max_a: "100", max_b: "400", min_lp: "190" } }, "add"),
  L.poolAgreedText({ agreed: { lp: "50", min_a: "9", min_b: "30" } }, "remove"),
  L.poolAgreedText({}, "create"),
  L.poolAgreedText(null, "add"),
  L.poolAgreedText({ agreed: { max_a: "100", max_b: "-4", min_lp: "1" } }, "add"),
  L.poolAgreedText({ agreed: { max_a: "1,2", max_b: "4", min_lp: "1" } }, "add"),
  L.poolAgreedText({ agreed: { lp: "5", min_a: "1" } }, "remove")],
  [",max_a=100,max_b=400,min_lp=190", ",lp=50,min_a=9,min_b=30", "", null, null, null, null]); }

// 0.23.7 (Jef 2026-12-12, "WTF is LP token", "pull the LP data out too ... details on a subpage"):
// pool shares leave the token list and get "Your pools" plus a page of their own.
{ const L = await import("./qml/logic.mjs");
  const known = [{ definition: "NAMESDEF", symbol: "NAMES", decimals: 0 }, { definition: "WLEZDEF", symbol: "wLEZ", decimals: 0 }]
  const pools = { pools: [{ pool: "POOL1", a: "NAMESDEF", b: "WLEZDEF", reserve_a: "10000000", reserve_b: "10000000", lp_definition: "LPDEF", lp_supply: "10000000", swap_fee_bps: "30" }] }
  const rows = [{ key: "k1", canonical: true, definition: "LPDEF", symbol: "LP Token", amount: "9,999,000", account: "Public/LPACCT", asset: { base: "9999000" } },
                { key: "k2", canonical: true, definition: "NAMESDEF", symbol: "NAMES", amount: "69,410,000,000" },
                { key: "k3", lez: true, symbol: "LEZ", amount: "5" }]
  const share = L.poolShares(rows, pools, known)[0]
  check("pool shares: out of the token list (known pool, or the exchange's \"LP Token\" before pools are read)", [
    L.withoutPoolShares(rows, pools).map(r => r.key), L.withoutPoolShares(rows, null).map(r => r.key),
    L.isPoolShareRow({ canonical: true, definition: "X", symbol: "LP Token" }, null), L.isPoolShareRow({ canonical: true, definition: "NAMESDEF", symbol: "NAMES" }, pools)],
    [["k2", "k3"], ["k2", "k3"], true, false])
  check("pool shares: named by their pool, the share and what it's worth", [share.title, share.line, share.share, share.addresses.map(a => a.label)],
    ["NAMES / wLEZ pool", "9,999,000 NAMESWLEZ · 99.99% of the pool · about 9,999,000 NAMES + 9,999,000 wLEZ", "99.99%", ["Pool", "Held at", "NAMESWLEZ"]])
  check("pool share page: share, worth, holdings, price, fee, locked", share.lines.map(l => l.label + ": " + l.value), [
    "Your share: 99.99% of the pool (9,999,000 of 10,000,000 NAMESWLEZ)",
    "Worth now: about 9,999,000 NAMES + 9,999,000 wLEZ, what you'd get back if you took it all out",
    "Pool holds: 10,000,000 NAMES and 10,000,000 wLEZ", "Price: 1 NAMES = 1 wLEZ",
    "Swap fee: 0.3% of each swap, kept in the pool: it adds to what every share is worth",
    "Locked: 1,000 NAMESWLEZ stay in the pool forever, so it is never empty",
    "Name: NAMESWLEZ is the wallet's name for this pool's token (on chain the exchange calls every pool's token \"LP Token\")"])
  check("lpSymbol: the pair's symbols in capitals (Jef: \"called like NAMESWLEZ\")", [L.lpSymbol("NAMES", "wLEZ"), L.lpSymbol("TKNA", "wLEZ"), L.lpSymbol("", "wLEZ"), L.lpSymbol("a-b", "c d")],
    ["NAMESWLEZ", "TKNAWLEZ", "LP", "ABCD"])
  check("pool shares: before the pools are read, a share says so", [L.poolShares(rows, null, known).map(s => [s.title, s.line, s.known])],
    [[["Pool share", "Reading which pool it is…", false]]])
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8")
  check("Main.qml: Assets and Swap use the rows without pool shares; Your pools opens a page", [
    qml.includes("model: root.walletTab === \"assets\" && root.poolDetail === \"\" ? root.assetRowsShown : []"),
    qml.includes("Logic.swapTokens(knownTokens, addedTokens, assetRowsShown, wrappedNative)"),
    qml.includes("Logic.swapFromRows(assetRowsShown, swapKnownTokens"),
    qml.includes('text: "Your pools"'), qml.includes('text: "‹ Back to Assets"'), qml.includes('root.poolStart("remove", s.a, s.b)')],
    [true, true, true, true, true, true]) }

// Names 0.21.18: the wallet's accounts are not read every 6 s while none has funds.
{
  const L = await import("./qml/logic.mjs");
  check("walletRecheckMs: no funds is 3 to 5 minutes, spread by the draw", [
    L.walletRecheckMs(L.WALLET_NO_FUNDS, 0), L.walletRecheckMs(L.WALLET_NO_FUNDS, 0.5), L.walletRecheckMs(L.WALLET_NO_FUNDS, 0.999999),
    L.walletRecheckMs(L.WALLET_NO_FUNDS, NaN), L.walletRecheckMs(L.WALLET_NO_FUNDS, 7),
  ], [180000, 240000, 299999, 180000, 180000]);
  check("walletRecheckMs: never the old 6 s once the wallet said no funds", [0, 0.1, 0.3, 0.7, 0.9].every((r) => L.walletRecheckMs(L.WALLET_NO_FUNDS, r) >= 180000), true);
  check("walletRecheckMs: a wallet module not running (no account read) 30 s; before the first answer 6 s", [
    L.walletRecheckMs("The wallet module is not running.", 0.4), L.walletRecheckMs("", 0.4), L.walletRecheckMs(undefined, 0.4),
  ], [30000, 6000, 6000]);
  check("balanceShowsFunds: a public account holding LEZ; private, zero, unknown and nothing don't count", [
    L.balanceShowsFunds({ accounts: [{ account: "Public/A", kind: "public", balance: "0" }, { account: "Public/B", kind: "public", balance: "1500" }] }),
    L.balanceShowsFunds({ accounts: [{ account: "Public/A", kind: "public", balance: "000" }, { account: "Private/P", kind: "private", balance: "9" }] }),
    L.balanceShowsFunds({ accounts: [{ account: "Public/A", kind: "public", balance: null }] }),
    L.balanceShowsFunds(null), L.balanceShowsFunds(undefined), L.balanceShowsFunds({}),
  ], [true, false, false, false, false, false]);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml: the no-funds wallet re-check is slow and drawn again at each ask; funds seen ask at once", [
    qml.includes("interval: Logic.walletRecheckMs(root.walletProblem, root.walletRecheckDraw)"),
    qml.includes("onTriggered: { root.walletRecheckDraw = Logic.walletRecheckDraw(); root.loadWallet(false) }"),
    qml.includes('walletProblem = funded.length > 0 ? "" : Logic.walletProblemOf(value.accounts)'),
    qml.includes("if (wallet.length === 0 && (walletProblem === Logic.WALLET_NO_FUNDS || walletProblem === Logic.WALLET_NOT_READ) && Logic.balanceShowsFunds(value))"),
    qml.includes("interval: /not running/.test(root.walletProblem) ? 30000 : 6000"),
  ], [true, true, true, true, false]);
  // 0.24.5, found live: new money showed on the register page only after up to 10 minutes.
  check("Main.qml: Check the wallet again reads the main account, says Checking until the answer, then the result", [
    qml.includes('text: root.walletChecking ? "Checking…" : "Check the wallet again"') && qml.includes("onPressed: root.checkWallet()"),
    /askLater\("wallet_check", \[start\], function\(value\) \{\s+if \(value && value\.reading === true\)/.test(qml),
    /function checked\(ok, message\) \{\s+if \(ok\) \{\s+loadWallet\(false\)\s+return/.test(qml),
    /if \(!\(reply && reply\.updating === true\)\)\s+walletChecked\(/.test(qml),
  ], [true, true, true, true]);
  // The unread-count timer stays at 15 s: msg_status reads the main name only on the module's
  // slow plan (5-8 min, lib.rs main_reread_after) and joins Waku only when messages are on.
  const lib = readFileSync(new URL("../basecamp-module/rust-lib/src/lib.rs", import.meta.url), "utf8");
  const msgRs = readFileSync(new URL("../basecamp-module/rust-lib/src/msg.rs", import.meta.url), "utf8");
  check("module: msg_status's main-name reads follow the slow plan; the delivery node waits for messages on, Messages opened or Nearby phones on", [
    lib.includes("let every = if self.main_reads.take(now, main_reread_after(jitter_random())) { std::time::Duration::ZERO } else { MAIN_READ_KEEP };"),
    lib.includes("const MAIN_REREAD_EVERY: std::time::Duration = std::time::Duration::from_secs(5 * 60);"),
    /pub fn pump\(&self, dir: &Path\) \{\n\s+if self\.ensure_identity\(dir\)\.is_err\(\) \{\n\s+return;\n\s+\}\n\s+let wanted = self\.transport_wanted\(\);\n\s+if !wanted && self\.lock_state\(\)\.mesh == Mode::Off \{\n\s+return;/.test(msgRs),
  ], [true, true, true]);
}

// Names 0.21.18: a quiet balance tick drives the module's one-account-at-a-time reads.
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const tick = qml.slice(qml.indexOf("function tickCliBalance()"), qml.indexOf("function tickCliBalance()") + 400);
  check("balance tick: every 10 s, quiet (never blanks, never asks again on updating)", [
    L.BALANCE_TICK_MS,
    qml.includes("interval: Logic.BALANCE_TICK_MS"),
    qml.includes("onTriggered: root.tickCliBalance()"),
    tick.includes('askLater("cli_balance"'),
    tick.includes("cliBalance = undefined"),
    tick.includes("againWhenFree"),
  ], [10000, true, true, true, false, false]);
  const lib = readFileSync(new URL("../basecamp-module/rust-lib/src/lib.rs", import.meta.url), "utf8");
  const cliRs = readFileSync(new URL("../basecamp-module/rust-lib/src/cli.rs", import.meta.url), "utf8");
  check("module: no public account read in the balance or account-list reads; membership from the wallet's own list", [
    cliRs.includes('run_split(setup, vec!["balance".to_owned()], "--no-public"'),
    cliRs.includes('"--no-public-balances"'),
    lib.includes("cli::balances_by("),
    lib.includes("fn lez_account_tick(&mut self, setup: &cli::Setup, read: &Value)"),
  ], [true, true, false, true]);
}

// 0.23.5 (Jef, "why two"): an added token account at 0 isn't listed while the token is held at the receive address.
{ const L = await import("./qml/logic.mjs");
  const A = "27KREuzK1cUiEhKH1Y4sH9295dBRJJ3jE8UrcxJ6dE7F", B = "HeQzqXzpAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAARrQ7", D = "F21hegrubm5UKSFQ8MienJXEqMrHL4J46GZUy9MBXEnk";
  const known = [{ symbol: "NAMES", name: "Names", definition: D, decimals: 0 }];
  const blocks = [{ account: "Public/" + A, assets: [], canonical: [{ definition: D, base: "69420000000", ata: "9rkoj4", symbol: "NAMES" }] }, { account: "Public/" + B, assets: [], canonical: [] }];
  const added = [{ account: "Public/" + B, definition: D, state: "ready", symbol: "NAMES" }];
  const rows = L.assetRows(blocks, known, [], A, null, added).filter(r => r.definition === D);
  const empty = L.assetRows([blocks[1]], known, [], A, null, added).filter(r => r.definition === D);
  check("assetRows: one NAMES row while the receive address holds it; the empty added account shows when nothing else does",
    [rows.length, rows[0] && rows[0].amount, empty.length], [1, "69,420,000,000", 1]); }

{ const L = await import("./qml/logic.mjs");
  const known = [{ symbol: "TKNA", definition: "DA", decimals: 18 }, { symbol: "TKNB", definition: "DB", decimals: 18 }];
  check("poolRowText: at most 4 decimals", [L.poolRowText({ a: "DA", b: "DB", reserve_a: "503497600000000000000", reserve_b: "496537382485198630026" }, known)],
    ["TKNA / TKNB · 503.4976 TKNA and 496.5373 TKNB"]); }

// 0.23.8 (redo token Send): every place a public token can sit counts (CLI token account,
// main account's receive address/ATA, added/other public holding accounts), Assets / gear /
// opened row / From picker / Review all agree on the total, Review names the real source, and
// split/short amounts fail plainly before pressing Send.
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const MAIN = "27KREuzK1cUiEhKH1Y4sH9295dBRJJ3jE8UrcxJ6dE7F";
  const DEF = "F21hegrubm5UKSFQ8MienJXEqMrHL4J46GZUy9MBXEnk";
  const ATA = "9rkoj4EshYV5d5nkXoF5mkyCPBudCxvjhsU7gxyhLrUe";
  const TA = "DCU7w4p6B82HJ4v9Rs7HG4YtjB1MDmiU8pCqSTRPhf9z";
  const ADDED = "HeQzqXzpAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAARrQ7";
  const PROG = "FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y";
  const known = [
    { symbol: "NAMES", name: "Names", definition: DEF, decimals: 0 },
    { symbol: "TKNA", name: "Token A", definition: "TKNAdefFWX11111111111111111111111111111111", decimals: 18 },
  ];
  const cliAccounts = [
    { account: "Public/" + MAIN, kind: "public", label: "Main", default: true },
    { account: "Public/" + TA, kind: "public", label: "token:F21hegru", default: false },
    { account: "Public/" + ADDED, kind: "public", label: "Names", default: false },
  ];
  const addedList = [{ account: "Public/" + ADDED, definition: DEF, name: "Names", state: "ready" }];
  const blockMain = (ataAmt) => ({
    account: "Public/" + MAIN, found: true, assets: [{ symbol: "LEZ", name: "Native", amount: "10,000,000" }],
    canonical: ataAmt ? L.canonicalAssets([{ program: PROG, older: false, definition: DEF, name: "Names", amount: ataAmt, ata: "Public/" + ATA }]) : [],
  });
  const blockAcc = (id, amt) => ({
    account: "Public/" + id, found: true, assets: [{ symbol: "LEZ", name: "Native", amount: "0" }],
    canonical: amt !== null ? L.canonicalAssets([{ program: PROG, older: false, definition: DEF, name: "Names", amount: amt }]) : [],
  });

  // Case 1: ONLY at the main account's receive address (ATA), no token account yet.
  {
    const aRows = L.assetRows([blockMain("69409999800")], known, [], MAIN, null, []);
    const p = L.tokenPlaces(DEF, aRows, null, [], {}, [cliAccounts[0]], MAIN, known);
    const plan = L.tokenSendPlan(p, "222", known);
    check("0.23.8 case 1 (ATA only, no token account yet)", [
      aRows.filter(r => r.definition === DEF).map(r => r.amount),
      p.total, p.autoBalance, p.tokenAccount, p.ata, p.otherAccounts.length,
      plan.ok, plan.mode, plan.source, plan.needsTopUp, plan.createsTokenAccount, plan.topUp,
      plan.fromLine.includes("9rkoj4…LrUe") && plan.fromLine.includes("sets up a NAMES token account"),
      L.tokenSendTarget(DEF, plan, false, true),
    ], [
      ["69,409,999,800"], "69409999800", "69409999800", "", ATA, 0,
      true, "auto", "auto", true, true, "222", true,
      JSON.stringify({ definition: DEF, from: "auto" }),
    ]);
  }

  // Case 2: ATA holds tokens, CLI token account exists at 0.
  {
    const aRows = L.assetRows([blockMain("69410000000"), blockAcc(TA, "0")], known, [], MAIN, null, []);
    const p = L.tokenPlaces(DEF, aRows, null, [], {}, cliAccounts, MAIN, known);
    const plan = L.tokenSendPlan(p, "222", known);
    check("0.23.8 case 2 (ATA + empty token account)", [
      p.total, p.tokenAccount, p.tokenAccountBalance, p.ataBalance,
      plan.ok, plan.needsTopUp, plan.createsTokenAccount,
      plan.fromLine.includes("9rkoj4…LrUe") && plan.fromLine.includes("DCU7w4…hf9z"),
    ], [
      "69410000000", TA, "0", "69410000000",
      true, true, false, true,
    ]);
  }

  // Case 3: ONLY in the CLI token account (DCU7 = 200, ATA = 0).
  {
    const aRows = L.assetRows([blockMain(null), blockAcc(TA, "200")], known, [], MAIN, null, addedList);
    const p = L.tokenPlaces(DEF, aRows, null, [], {}, cliAccounts, MAIN, known);
    const okPlan = L.tokenSendPlan(p, "150", known);
    const shortPlan = L.tokenSendPlan(p, "250", known);
    check("0.23.8 case 3 (token account only)", [
      aRows.filter(r => r.definition === DEF).map(r => r.amount),
      p.total, p.autoBalance, p.tokenAccountBalance, p.ataBalance,
      okPlan.ok, okPlan.mode, okPlan.needsTopUp, okPlan.fromLine,
      shortPlan.ok, shortPlan.mode, shortPlan.problem.includes("200") && shortPlan.problem.includes("DCU7w4…hf9z") && shortPlan.problem.includes("less than 250"),
    ], [
      ["200"], "200", "200", "200", "0",
      true, "auto", false, "Your NAMES token account DCU7w4…hf9z (200)",
      false, "short", true,
    ]);
  }

  // Case 4: ONLY in the "Add a token" account (HeQz = 500, DCU7 = none, ATA = 0).
  {
    const aRows = L.assetRows([blockMain(null), blockAcc(ADDED, "500")], known, [], MAIN, null, addedList);
    const p = L.tokenPlaces(DEF, aRows, null, [], {}, [cliAccounts[0], cliAccounts[2]], MAIN, known);
    const plan = L.tokenSendPlan(p, "300", known);
    check("0.23.8 case 4 (Add-a-token account only)", [
      aRows.filter(r => r.definition === DEF).map(r => r.amount),
      p.total, p.autoBalance, p.otherAccounts.length, p.otherAccounts[0].account,
      plan.ok, plan.mode, plan.source, plan.needsTopUp, plan.fromLine,
      L.tokenSendTarget(DEF, plan, false, true),
    ], [
      ["500"], "500", "0", 1, "Public/" + ADDED,
      true, "account", "Public/" + ADDED, false, "Your NAMES account HeQzqX…RrQ7 (500)",
      JSON.stringify({ definition: DEF, from: "Public/" + ADDED }),
    ]);
  }

  // Case 5: Jef's exact real wallet (ATA 69,409,999,800 + DCU7 200 + HeQz 0 = 69,410,000,000).
  {
    const aRows = L.assetRows([blockMain("69409999800"), blockAcc(TA, "200"), blockAcc(ADDED, "0")], known, [], MAIN, null, addedList);
    const namesRows = aRows.filter(r => r.definition === DEF);
    const holdings = [
      { account: "Public/" + ADDED, account_kind: "public", definition: DEF, name: "Names", balance: "0" },
      { account: "Public/" + TA, account_kind: "public", definition: DEF, name: "Names", balance: "200" },
    ];
    const byDef = [{
      definition: DEF, name: "Names",
      token_account: "Public/" + TA, token_account_balance: "200",
      ata: "Public/" + ATA, ata_balance: "69409999800",
      other: [{ account: "Public/" + ADDED, account_kind: "public", definition: DEF, name: "Names", balance: "0" }],
    }];
    const taMap = { [DEF]: "Public/" + TA };
    // Never double-counts whether read from assetRows alone, byDefinition, or both together.
    const pBoth = L.tokenPlaces(DEF, aRows, holdings, byDef, taMap, cliAccounts, MAIN, known);
    const pAssetsOnly = L.tokenPlaces(DEF, aRows, null, [], {}, cliAccounts, MAIN, known);
    const pByDefOnly = L.tokenPlaces(DEF, [], holdings, byDef, taMap, cliAccounts, MAIN, known);
    const plan150 = L.tokenSendPlan(pBoth, "150", known);
    const plan222 = L.tokenSendPlan(pBoth, "222", known);
    const planAll = L.tokenSendPlan(pBoth, "69410000000", known);
    const planOver = L.tokenSendPlan(pBoth, "69410000001", known);
    // buildSendFromRows deduplicates even when walletRows has public token entries.
    const wRows = [
      { id: "lez-public", kind: "lez", title: "Public account", address: "Public/" + MAIN, balance: "10000000", fromPrivate: false, definition: "", canSend: true },
      { id: "token-" + DEF + "-public", kind: "token", title: "Names", balance: "200", fromPrivate: false, definition: DEF, canSend: true },
      { id: "token-" + DEF + "-private", kind: "token", title: "Names", balance: "50", fromPrivate: true, definition: DEF, canSend: true },
    ];
    const from04 = L.buildSendFromRows(wRows, aRows, holdings, byDef, taMap, cliAccounts, MAIN, known, "0.4");
    const from03 = L.buildSendFromRows(wRows, [], holdings, [], {}, cliAccounts, MAIN, known, "0.3");
    const sendRow = L.tokenSendRowFromPlaces(pBoth, known);
    check("0.23.8 case 5 (Jef's 3-place wallet: Assets, Send row, From list, Review all agree on 69,410,000,000)", [
      namesRows.length, namesRows[0].amount, namesRows[0].places.length,
      L.assetPlacesLine(namesRows[0].places, DEF, known),
      pBoth.total, pAssetsOnly.total, pByDefOnly.total,
      sendRow.balance, sendRow.amountShown,
      from04.filter(r => r.definition === DEF).length,
      from04.filter(r => r.definition === DEF)[0].amountShown,
      from04.some(r => r.fromPrivate),
      from03.some(r => r.fromPrivate),
      plan150.ok, plan150.needsTopUp, plan150.fromLine,
      plan222.ok, plan222.needsTopUp, plan222.topUp, plan222.fromLine,
      planAll.ok, planAll.topUp,
      planOver.ok, planOver.mode, planOver.problem.includes("69,410,000,000") && planOver.problem.includes("DCU7w4…hf9z") && planOver.problem.includes("9rkoj4…LrUe"),
    ], [
      1, "69,410,000,000", 2,
      "69,409,999,800 at receive address 9rkoj4…LrUe · 200 in DCU7w4…hf9z",
      "69410000000", "69410000000", "69410000000",
      "69410000000", "69,410,000,000",
      1, "69,410,000,000", false, true,
      true, false, "Your NAMES token account DCU7w4…hf9z (200)",
      true, true, "22", "Your NAMES token account DCU7w4…hf9z (200), topped up with 22 from your receive address 9rkoj4…LrUe",
      true, "69409999800",
      false, "short", true,
    ]);
  }

  // Case 6: Split across DCU7 (200) + HeQz (500), ATA = 0 -> 150 from DCU7, 400 from HeQz, 600 refused plainly.
  {
    const aRows = L.assetRows([blockMain(null), blockAcc(TA, "200"), blockAcc(ADDED, "500")], known, [], MAIN, null, addedList);
    const p = L.tokenPlaces(DEF, aRows, null, [], {}, cliAccounts, MAIN, known);
    const p150 = L.tokenSendPlan(p, "150", known);
    const p400 = L.tokenSendPlan(p, "400", known);
    const p600 = L.tokenSendPlan(p, "600", known);
    check("0.23.8 case 6 (split across DCU7 200 + HeQz 500)", [
      aRows.filter(r => r.definition === DEF).map(r => r.amount),
      p.total, p.autoBalance, p.otherAccounts[0].balance,
      p150.ok, p150.mode, p150.source,
      p400.ok, p400.mode, p400.source, p400.fromLine,
      p600.ok, p600.mode,
      p600.problem.includes("700 NAMES") && p600.problem.includes("200 in DCU7w4…hf9z") && p600.problem.includes("500 in HeQzqX…RrQ7") && p600.problem.includes("at most 500 from HeQzqX…RrQ7"),
    ], [
      ["700"], "700", "200", "500",
      true, "auto", "auto",
      true, "account", "Public/" + ADDED, "Your NAMES account HeQzqX…RrQ7 (500)",
      false, "split", true,
    ]);
  }

  // Case 7: All three places non-zero (DCU7 = 200, ATA = 1000, HeQz = 500; total = 1700).
  {
    const aRows = L.assetRows([blockMain("1000"), blockAcc(TA, "200"), blockAcc(ADDED, "500")], known, [], MAIN, null, addedList);
    const p = L.tokenPlaces(DEF, aRows, null, [], {}, cliAccounts, MAIN, known);
    const p800 = L.tokenSendPlan(p, "800", known);
    const p1500 = L.tokenSendPlan(p, "1500", known);
    check("0.23.8 case 7 (all 3 places non-zero: 200 + 1000 + 500 = 1700)", [
      aRows.filter(r => r.definition === DEF).map(r => r.amount),
      p.total, p.autoBalance,
      p800.ok, p800.mode, p800.topUp,
      p1500.ok, p1500.mode,
      p1500.problem.includes("1,700 NAMES") && p1500.problem.includes("at most 1,200 (DCU7w4…hf9z plus receive address 9rkoj4…LrUe)"),
    ], [
      ["1,700"], "1700", "1200",
      true, "auto", "600",
      false, "split", true,
    ]);
  }

  // Case 8: Another account's ATA is NOT spendable; decimals & non-official/private targets stay clean.
  {
    const otherAtaRow = { account: "Public/" + ADDED, priv: false, canonical: true, older: false, ata: "Public/" + ATA, definition: DEF, symbol: "NAMES", asset: { base: "999" } };
    const pOther = L.tokenPlaces(DEF, [otherAtaRow], null, [], {}, cliAccounts, MAIN, known);
    const dummyPlan = { ok: true, mode: "auto", source: "auto" };
    check("0.23.8 case 8 (non-main ATA excluded; decimals + private/non-official unchanged)", [
      pOther.total, pOther.ataBalance,
      L.wholeAmountToBase("1.5", 18),
      L.tokenAmountDisplay("1500000000000000000", known[1].definition, known),
      L.tokenSendTarget(DEF, dummyPlan, true, true),
      L.tokenSendTarget(DEF, dummyPlan, false, false),
    ], [
      "0", "0",
      "1500000000000000000", "1.5",
      DEF, DEF,
    ]);
  }

  // Wiring checks in Main.qml.
  check("0.23.8: Main.qml wires unified token Send (Assets, gear, From, Review, job refresh, timer)", [
    qml.includes("Logic.tokenPlaces(r.definition, assetRowsNow, tokenHoldings, tokenByDefinition, tokenAccountsMap, cliAccounts, myPublic, knownTokens)"),
    qml.includes("readonly property var sendFromRows: Logic.buildSendFromRows("),
    qml.includes("var found = sendFromRows.filter(function(row) { return sendRowIsCurrent(row) })"),
    qml.includes("var plan = root.sendTokenPlan()"),
    qml.includes("Logic.tokenSendTarget(definition, plan, tokenFromPrivate, isOfficialPublic)"),
    qml.includes('root.sendState(tokRow.sendRow).enabled; text: "Send"'),
    qml.includes('label: root.sendingLine() !== "" ? "Sending…"'),
    qml.includes('root.section === "wallet" && root.tokenProgram !== ""'),
    !qml.includes('root.section === "tokens"'),
    qml.includes("if (walletNet === \"0.4\")\n                loadBridgeNet(true)"),
  ], [true, true, true, true, true, true, true, true, true, true]);
}

// Pools round — Bug 1: done lines carry block (from module or log_tail) and fee (pool and swap).
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("jobBlock: module block, last log_tail block, error/empty/null", [
    L.jobBlock({ block: 15162 }),
    L.jobBlock({ block: null, log_tail: "submitted ab\napplied in block 3\nsubmitted cd\napplied in block 15164\nfee paid: 2204704\n{\"tx\":\"cd\"}" }),
    L.jobBlock({ log_tail: "Error: refused" }),
    L.jobBlock(null),
  ], ["15162", "15164", "", ""]);
  check("jobDoneLine: block and fee when known, plain done otherwise", [
    L.jobDoneLine("Creating the TKNB / wLEZ pool", { block: 15162, fee: { paid: "3584600" } }),
    L.jobDoneLine("Creating the TKNB / wLEZ pool", {}),
  ], [
    "Creating the TKNB / wLEZ pool: done, in block 15162 (network fee 3,584,600).",
    "Creating the TKNB / wLEZ pool: done.",
  ]);
  const doneMatches = qml.split("say(Logic.jobDoneLine(job.label, value), false)").length - 1;
  check("Main.qml: pool and swap both use jobDoneLine", [qml.includes("say(Logic.jobDoneLine(job.label, value), false)"), doneMatches], [true, 2]);
}

// Pools round — Bug 2: shownMore compares grouped/decimal amounts as text; poolAccountFor, poolStartPrice, poolShares, namesHeldInRows.
{
  const L = await import("./qml/logic.mjs");
  check("shownMore: grouped, decimal, equal, non-number, >2^53", [
    L.shownMore("29,564", "1,000"),
    L.shownMore("1,000", "29,564"),
    L.shownMore("1,000.5", "1,000.25"),
    L.shownMore("9", "10"),
    L.shownMore("496.5373", "496.5373"),
    L.shownMore("x", "0"),
    L.shownMore("12345678901234567890123", "12345678901234567890122"),
  ], [true, false, true, false, false, false, true]);
  check("poolAccountFor: picks grouped 29,564 over 1,000",
    L.poolAccountFor([
      { account: "Public/9gV6", definition: "W", amount: "1,000", ata: "" },
      { account: "Public/4mHX", definition: "W", amount: "29,564", ata: "" },
    ], "W"),
    "Public/4mHX");
  check("poolStartPrice: grouped() for prices >= 1000",
    L.poolStartPrice("1", "10000", "A", "B"),
    "1 A = 10,000 B");
  check("namesHeldInRows: uses asset.base, falls back only on whole grouped amounts, skips decimals without base", [
    L.namesHeldInRows([
      { asset: { base: "1500" }, amount: "1.5" },
      { asset: { base: "250" }, amount: "0.25" },
    ], () => true),
    L.namesHeldInRows([{ amount: "1,000" }], () => true),
    L.namesHeldInRows([{ amount: "1.5" }], () => true),
    L.namesHeldInRows([], () => true),
  ], ["1750", "1000", "", ""]);
  check("poolShares fallback: decimal shown amount without asset.base becomes 0, not stripped digits",
    L.poolShares(
      [{ key: "k1", canonical: true, definition: "DLP", symbol: "LP Token", account: "Public/A", amount: "1.5" }],
      { pools: [{ pool: "P", a: "DA", b: "DB", lp_definition: "DLP", lp_supply: "100", reserve_a: "100", reserve_b: "100", swap_fee_bps: "30" }] },
      [{ symbol: "A", definition: "DA", decimals: 0 }, { symbol: "B", definition: "DB", decimals: 0 }],
    )[0].held,
    "0");
}

// Pools round — Bug 3: swap clears stale Get token (pool-filtered) and matches Pay row by token too.
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("swapToKept: keeps offered non-pay token, clears missing/same/empty/null", [
    L.swapToKept([{ definition: "A" }, { definition: "B" }], "B", "C"),
    L.swapToKept([{ definition: "A" }, { definition: "B" }], "Z", "C"),
    L.swapToKept([{ definition: "A" }, { definition: "B" }], "A", "A"),
    L.swapToKept([], "A", "C"),
    L.swapToKept(null, "A", "C"),
  ], ["B", "", "", "", ""]);
  const WLEZ = "DWLEZ", COLLATERAL = "DCOLL", TKNA = "DTKNA", TKNB = "DTKNB", NAMES = "DNAMES";
  const wrapped = { symbol: "wLEZ", name: "Wrapped LEZ", definition: WLEZ, decimals: 0 };
  const known = [
    { symbol: "COLLATERAL", definition: COLLATERAL, decimals: 0 },
    { symbol: "TKNA", definition: TKNA, decimals: 18 },
    { symbol: "TKNB", definition: TKNB, decimals: 18 },
    { symbol: "NAMES", definition: NAMES, decimals: 0 },
    wrapped,
  ];
  const pairs = L.poolPairs({ pools: [{ a: TKNA, b: TKNB }, { a: WLEZ, b: NAMES }] });
  check("swapToKept + swapToWithPools: COLLATERAL clears wLEZ once pools are known, keeps it while pools are null", [
    L.swapToKept(L.swapToWithPools(L.swapToTokens(known, COLLATERAL, [], wrapped), COLLATERAL, pairs, wrapped), WLEZ, COLLATERAL),
    L.swapToKept(L.swapToWithPools(L.swapToTokens(known, COLLATERAL, [], wrapped), COLLATERAL, null, wrapped), WLEZ, COLLATERAL),
  ], ["", WLEZ]);
  check("swapFromPicked: matches account, token, and receive-address flag", [
    L.swapFromPicked({ account: "Public/M", definition: L.NATIVE_LEZ, ata: "" }, "Public/M", L.NATIVE_LEZ, false),
    L.swapFromPicked({ account: "Public/M", definition: L.NATIVE_LEZ, ata: "" }, "Public/M", WLEZ, false),
    L.swapFromPicked({ account: "Public/M", definition: WLEZ, ata: "ATA1" }, "Public/M", WLEZ, false),
    L.swapFromPicked({ account: "Public/M", definition: WLEZ, ata: "ATA1" }, "Public/M", WLEZ, true),
  ], [true, false, false, true]);
  check("Main.qml: swap uses swapToKept, onSwapToNowChanged, and swapFromPicked", [
    qml.includes("swapTo = Logic.swapToKept(Logic.swapToWithPools("),
    qml.includes("swapTo = Logic.swapToKept(swapToNow, swapTo, swapFromDef)"),
    qml.includes("onSwapToNowChanged:"),
    qml.includes("Logic.swapFromPicked(modelData, root.swapFrom, root.swapFromDef, root.swapFromAta)"),
    !qml.includes('root.swapFrom === modelData.account && root.swapFromAta === (modelData.ata !== "")'),
  ], [true, true, true, true, true]);
}

// Pools round — Bug 4: accurate pool plan heading, notes, working fee line, stripped base-unit tail, narrow layout.
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("poolPlanHeading: never claims checked",
    [/checked/i.test(L.poolPlanHeading()), L.poolPlanHeading()],
    [false, "worked out from the pool now"]);
  const bareNotes = L.poolPlanNotes("create", { bare: true });
  const checkedNotes = L.poolPlanNotes("create", { bare: false });
  const unknownNotes = L.poolPlanNotes("add", null);
  check("poolPlanNotes: three states, no 1% on create, 1% on add, Network fee on all", [
    bareNotes[0].includes("can't try the call"),
    checkedNotes.some((l) => l.includes("1%")),
    checkedNotes[0].includes("tried on this computer when you press"),
    unknownNotes.some((l) => l.includes("1%")),
    unknownNotes[0].includes("isn't tried until you press"),
    unknownNotes[0].includes("tried on this computer"),
    [bareNotes, checkedNotes, unknownNotes].every((ns) => ns.some((l) => l.startsWith("Network fee"))),
  ], [true, false, true, true, true, false, true]);
  const wLabel = "Adding to the A / B pool";
  const wBare = L.poolWorkingLine(wLabel, { about: "11209224" }, "This computer can't check the call first. If the network refuses it, its whole fee reserve is still paid.");
  check("poolWorkingLine: fee when simulated, no reserve figure when bare, plain sentence before fee", [
    L.poolWorkingLine(wLabel, { about: "2204704" }, "").endsWith("Network fee about 2.2M."),
    wBare.includes("couldn't try the call first"),
    wBare.includes("11.21M"),
    L.poolWorkingLine(wLabel, null, ""),
  ], [true, true, false, wLabel + ": sending it publicly, one block at a time (about a minute or more)."]);
  const planLines = L.poolPlanLines(
    { name_a: "TKNB", name_b: "wLEZ", shown_a: "50 TKNB (50000000000000000000 base units)", shown_b: "50 base units of wLEZ", lp_yours: "49999999000", lp_locked: "1000", swap_fee_bps: "30" },
    "create", "TKNB", "wLEZ", "50", "50",
  );
  check("poolPlanLines: strips parenthesised base-unit tail when whole tokens are shown",
    planLines.find((l) => l.label === "You put in").value,
    "50 TKNB and 50 base units of wLEZ");
  check("Main.qml: pool plan uses poolPlanHeading, poolPlanNotes, poolWorkingLine, GridLayout; old heading gone", [
    !qml.includes('text: "checked before you sign" }'),
    qml.includes("Logic.poolPlanHeading()"),
    qml.includes("Logic.poolPlanNotes(root.poolKind, root.toolNow)"),
    qml.includes("Logic.poolWorkingLine(root.poolJob.label, root.poolJob.fee, root.poolJob.logTail)"),
  ], [true, true, true, true]);
}

// Pools round — Bug 5 guard: assetRows shows both blocks when the read reports the same token on two accounts (no merge bug).
{
  const L = await import("./qml/logic.mjs");
  const MAIN = "27KREuzK1cUiEhKH1Y4sH9295dBRJJ3jE8UrcxJ6dE7F";
  const ADDED = "21dsAddedAcct1111111111111111111111111111111";
  const DTKNB = "DTKNB11111111111111111111111111111111111111";
  const known = [{ symbol: "TKNB", name: "Token B", definition: DTKNB, decimals: 0 }];
  const blocks = [
    { account: "Public/" + MAIN, found: true, assets: [], canonical: [{ definition: DTKNB, symbol: "TKNB", amount: "9950", base: "9950", ata: "ATA9950" }] },
    { account: "Public/" + ADDED, found: true, assets: [], canonical: [{ definition: DTKNB, symbol: "TKNB", amount: "9950", base: "9950" }] },
  ];
  const added = [{ account: "Public/" + ADDED, definition: DTKNB, state: "ready", symbol: "TKNB" }];
  const tknbRows = L.assetRows(blocks, known, [], MAIN, null, added).filter((r) => r.definition === DTKNB);
  // Since the 0.23.8 Send redo a token's public places are one row with their total, so a stale
  // read of a move between two own accounts shows as a doubled total (19,900), not two rows. The
  // double comes from the read (bug 5; the fast re-read fixes it), not from the merge.
  check("assetRows (bug 5 guard): main ATA + added account both read at 9,950 sum into one row (stale read doubles it)", [
    tknbRows.length,
    tknbRows.map((r) => r.amount),
  ], [1, ["19,900"]]);
}

// Pools round — Bug 5b: unread own accounts never show false 0, empty states, or "Updated".
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const MAIN = "27KREuzK1cUiEhKH1Y4sH9295dBRJJ3jE8UrcxJ6dE7F";
  const ADDN = "HeQzqXzpAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAARrQ7";
  const WACC = "4mHXwlezAcct11111111111111111111111111111111";
  const WATCH = "9wAtchedAcct11111111111111111111111111111111";
  const DNAMES = "F21hegrubm5UKSFQ8MienJXEqMrHL4J46GZUy9MBXEnk";
  const DWLEZ = "DWLEZ111111111111111111111111111111111111111";

  const oneUnread = L.bridgeNetRows({ accounts: [{ account: "Public/" + MAIN, found: false, unread: true, canonical: [] }] });
  check("bridgeNetRows: carries unread and kept", [oneUnread[0].unread, oneUnread[0].kept], [true, false]);

  const threePlusWatched = [
    { account: "Public/" + MAIN, unread: true, watched: false, viewOnly: false },
    { account: "Public/" + ADDN, unread: true, watched: false, viewOnly: false },
    { account: "Public/" + WACC, unread: false, watched: false, viewOnly: false },
    { account: "Public/" + WATCH, unread: true, watched: true, viewOnly: false },
  ];
  check("assetsReading: counts only own blocks (3 own, 2 unread; watched ignored)",
    L.assetsReading(threePlusWatched),
    { unread: 2, of: 3 });

  const known = [
    { symbol: "NAMES", name: "Names", definition: DNAMES, decimals: 0 },
    { symbol: "wLEZ", name: "Wrapped LEZ", definition: DWLEZ, decimals: 0 },
  ];
  const added = [{ account: "Public/" + ADDN, definition: DNAMES, state: "ready", symbol: "NAMES" }];
  const blocksUnread = [
    { account: "Public/" + MAIN, found: false, unread: true, watched: false, viewOnly: false, assets: [], canonical: [] },
    { account: "Public/" + ADDN, found: true, unread: false, watched: false, viewOnly: false, assets: [{ symbol: "LEZ", name: "Native", amount: "1,000" }], canonical: [] },
    { account: "Public/" + WACC, found: true, unread: false, watched: false, viewOnly: false, assets: [], canonical: [{ definition: DWLEZ, symbol: "wLEZ", amount: "500", base: "500" }] },
  ];
  const rowsUnread = L.assetRows(blocksUnread, known, [], MAIN, null, added);
  const namesChecking = rowsUnread.find((r) => r.definition === DNAMES);
  const wlezRead = rowsUnread.find((r) => r.definition === DWLEZ);
  check("assetRows (bug 5b): added 0 row is Checking… while any own account is unread", [
    namesChecking.checking,
    L.assetAmountShown(namesChecking),
    wlezRead.checking,
    L.assetAmountShown(wlezRead),
  ], [true, "Checking…", false, "500"]);

  const blocksRead = [
    { account: "Public/" + MAIN, found: true, unread: false, watched: false, viewOnly: false, assets: [], canonical: [{ definition: DNAMES, symbol: "NAMES", amount: "69410000000", base: "69410000000", ata: "Public/ATA1" }] },
    blocksUnread[1],
    blocksUnread[2],
  ];
  const namesAfter = L.assetRows(blocksRead, known, [], MAIN, null, added).filter((r) => r.definition === DNAMES);
  check("assetRows (bug 5b): once main is read with ATA NAMES, one received row and no 0 row", [
    namesAfter.length,
    namesAfter[0].name.includes("received"),
    namesAfter[0].amount,
    namesAfter[0].checking,
  ], [1, true, "69,410,000,000", false]);

  const clock = (t) => "18:29";
  const hdrPartial = L.bridgeNetStatus({ read: { read_at: 1000, height: 15220, accounts: [] }, error: null }, clock, "", { unread: 2, of: 3 });
  const hdrDone = L.bridgeNetStatus({ read: { read_at: 1000, height: 15220, accounts: [] }, error: null }, clock, "", { unread: 0, of: 3 });
  check("bridgeNetStatus (bug 5b): Reading your accounts: 1 of 3 while unread, Updated once all read", [
    hdrPartial.line,
    hdrDone.line,
  ], [
    "Reading your accounts: 1 of 3 so far · block 15,220",
    "Updated 18:29 · block 15,220",
  ]);
  check("Main.qml: bug 5b bindings (assetsReading, assetAmountShown, empty states gated on unread)", [
    qml.includes("Logic.assetsReading(bridgeNetBlocks)"),
    qml.includes("Logic.assetAmountShown(tokRow.modelData)"),
    qml.includes("root.assetsReadingNow.unread === 0"),
    qml.includes("assetsReadingNow.unread > 0"),
  ], [true, true, true, true]);
}

// Pools round — Bug 6: sharePercent cap, clear notice on poolSend/swapSend, addTokenRows feeAtMost, poolKinds.
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("sharePercent (6a): 100 only when held === supply as text; capped at 99.99 otherwise", [
    L.sharePercent("49999999000", "50000000000"),
    L.sharePercent("9537", "10537"),
    L.sharePercent("5", "5"),
    L.sharePercent("1", "100000"),
  ], ["99.99", "90.51", "100", "0.001"]);
  check("poolRowText (6a): never shows yours 100% while 1,000 LP is locked",
    L.poolRowText(
      { a: "DA", b: "DB", reserve_a: "50", reserve_b: "50", lp_held: "49999999000", lp_supply: "50000000000" },
      [{ symbol: "A", definition: "DA", decimals: 0 }, { symbol: "B", definition: "DB", decimals: 0 }],
    ).endsWith("· yours 99.99%"),
    true);
  check("Main.qml (6b): poolSend and swapSend clear notice before starting", [
    /swapJob = job\s*\n\s*swapProblem = ""\s*\n\s*notice = ""/.test(qml),
    /poolJob = job\s*\n\s*poolProblem = ""\s*\n\s*notice = ""/.test(qml),
  ], [true, true]);
  const slots = {
    read: {
      accounts: [
        { account: "Public/LOW11111111111111111111111111111111111111", slot: "free", native: "1000000" },
        { account: "Public/ENOUGH111111111111111111111111111111111111", slot: "free", native: "5000000" },
      ],
    },
  };
  const info = { definition: "DTOK1111111111111111111111111111111111111111", name: "Demo" };
  const rowsFee = L.addTokenRows(slots, [], info, [], "", "5000000");
  check("addTokenRows (6c): rejects free account that cannot cover feeAtMost", [
    rowsFee[0].can,
    rowsFee[0].line,
    rowsFee[1].can,
    qml.includes("tokAddSlots && tokAddSlots.fee ? String(tokAddSlots.fee.at_most || \"\") : \"\""),
  ], [
    "",
    "Holds 1,000,000 LEZ; setting it up can hold up to 5,000,000 for the fee. Add LEZ first.",
    "set_up",
    true,
  ]);
  check("poolKinds (6d): Remove chip only when holding a pool share", [
    L.poolKinds(false).map((x) => x.k),
    L.poolKinds(true).map((x) => x.k),
    qml.includes("Logic.poolKinds(root.poolSharesNow.length > 0)"),
  ], [["create", "add"], ["create", "add", "remove"], true]);
}

// 0.23.8 (Neon job G): a token Send is never left half done.
{
  const Logic = await import("./qml/logic.mjs");
  const known = [{ definition: "TKNA1111111111111111111111111111111111111111", symbol: "TKNA", decimals: 6 }];
  const def = known[0].definition;

  // 1. listOf / assetPlacesLine with QML QVariantList-like object vs JS array; null -> "".
  const p0 = { ata: "Public/Ekxkh911111111111111111111111111111111111", base: "9990000000" };
  const p1 = { id: "GTPoB311111111111111111111111111111111111111", base: "10000000" };
  const qmlList = { 0: p0, 1: p1, length: 2 };
  check("0.23.8-G (1): listOf and assetPlacesLine accept QVariantList-like objects and null",
    [
      Logic.listOf(qmlList),
      Logic.listOf(null),
      Logic.assetPlacesLine(qmlList, def, known) === Logic.assetPlacesLine([p0, p1], def, known),
      Logic.assetPlacesLine(qmlList, def, known) !== "",
      Logic.assetPlacesLine(null, def, known),
    ],
    [[p0, p1], [], true, true, ""]);

  // 2. tokenSendFee: three check values, both exact lines, null cases, ceil(base*9/8) fallback.
  const quote89 = { base_fee_exec: 8, base_fee_stor: 8, next_base_fee_exec_ceiling: 9, next_base_fee_stor_ceiling: 9 };
  const f1 = Logic.tokenSendFee(quote89, { ok: true, needsTopUp: false, createsTokenAccount: false });
  const f2 = Logic.tokenSendFee(quote89, { ok: true, needsTopUp: true, createsTokenAccount: false });
  const f3 = Logic.tokenSendFee(quote89, { ok: true, needsTopUp: true, createsTokenAccount: true });
  const quoteFallback = { base_fee_exec: 8, base_fee_stor: 8 };
  const f1Fallback = Logic.tokenSendFee(quoteFallback, { ok: true, needsTopUp: false, createsTokenAccount: false });
  check("0.23.8-G (2): tokenSendFee three check values, exact lines, null cases, ceiling fallback",
    [
      [f1.steps, f1.about, f1.aboutMost, f1.held, f1.need],
      f1.line,
      [f2.steps, f2.about, f2.aboutMost, f2.held, f2.need],
      f2.line,
      [f3.steps, f3.about, f3.aboutMost, f3.need],
      Logic.tokenSendFee(null, { ok: true }),
      Logic.tokenSendFee({ base_fee_exec: 0 }, { ok: true }),
      Logic.tokenSendFee(quote89, { ok: false }),
      Logic.tokenSendFee(quote89, null),
      f1Fallback.held === f1.held && f1Fallback.need === f1.need,
    ],
    [
      [1, "230024", "703344", "5410017", "5898921"],
      "about 230,024 LEZ (703,344 if the recipient has no receive address yet). Your main account needs up to 5,898,921 LEZ while it runs.",
      [2, "596440", "1069760", "5410017", "6387825"],
      "about 596,440 LEZ in 2 steps (1,069,760 in 3 if the recipient has no receive address yet). Your main account needs up to 6,387,825 LEZ while it runs.",
      [3, "1069760", "1543080", "6876729"],
      null,
      null,
      null,
      null,
      true,
    ]);

  // 3. tokenSendFeeProblem / tokenSendFeeWarning: below about, between, above need, unknown balance.
  check("0.23.8-G (3): tokenSendFeeProblem and tokenSendFeeWarning ranges",
    [
      Logic.tokenSendFeeProblem(f2, "100000"),
      Logic.tokenSendFeeWarning(f2, "100000"),
      Logic.tokenSendFeeProblem(f2, "5500000"),
      Logic.tokenSendFeeWarning(f2, "5500000"),
      Logic.tokenSendFeeProblem(f2, "7000000"),
      Logic.tokenSendFeeWarning(f2, "7000000"),
      Logic.tokenSendFeeProblem(f2, null),
      Logic.tokenSendFeeWarning(f2, null),
    ],
    [
      "Your main account holds 100,000 LEZ, less than this send's fees (about 596,440). Add LEZ first.",
      "",
      "",
      "Your main account holds 5,500,000 LEZ. If that's too little, the send is refused before anything is sent.",
      "",
      "",
      "",
      "",
    ]);

  // 4. Constants pinned to cli/src/tokens.rs.
  const tokensRs = readFileSync(new URL("../cli/src/tokens.rs", import.meta.url), "utf8");
  check("0.23.8-G (4): fee constants pinned to cli/src/tokens.rs",
    [
      tokensRs.includes("UNCHECKED_TOKEN_CYCLES: u64 = 200_000"),
      tokensRs.includes("TOKEN_STEP_PAID_CYCLES: u64 = 60_000"),
      Logic.TOKEN_STEP_LIMIT,
      Logic.TOKEN_STEP_ROOM_CYCLES,
    ],
    [true, true, 600000, 60000]);

  // 5. tokenSendRunningLine: four cases; never "It's sent" or "don't send it again" while transfer_sent is false.
  const lbl = "Sending 12 TKNA to C6U8";
  const prepUnder = Logic.tokenSendRunningLine(lbl, 40, "0.4", { steps: 2, step: 1, doing: "moving 5 TKNA from your receive address into your token account", transfer_sent: false }, true);
  const prepMin = Logic.tokenSendRunningLine(lbl, 180, "0.4", { steps: 2, step: 1, doing: "moving 5 TKNA from your receive address into your token account", transfer_sent: false }, true);
  const xferSent = Logic.tokenSendRunningLine(lbl, 240, "0.4", { steps: 2, step: 2, doing: "the transfer", transfer_sent: true }, true);
  const preMulti = Logic.tokenSendRunningLine(lbl, 10, "0.4", null, true);
  const singleStep = Logic.tokenSendRunningLine(lbl, 20, "0.4", null, false);
  check("0.23.8-G (5): tokenSendRunningLine four cases and never says sent before transfer",
    [
      prepUnder,
      prepMin,
      xferSent,
      preMulti,
      singleStep === Logic.publicSendLine(lbl, 20, "0.4"),
      /It's sent|don't send it again/i.test(prepUnder) || /It's sent|don't send it again/i.test(prepMin) || /It's sent|don't send it again/i.test(preMulti),
    ],
    [
      lbl + ": step 1 of 2, moving 5 TKNA from your receive address into your token account. Waiting for its block. The transfer goes out once this lands.",
      lbl + ": step 1 of 2, moving 5 TKNA from your receive address into your token account. Waiting for its block, 3 min in all so far. The transfer goes out once this lands.",
      lbl + ": step 2 of 2, the transfer is sent; waiting for its block, 4 min in all so far. Don't send it again.",
      lbl + ": sending it publicly, in two or three steps (1–3 minutes).",
      true,
      false,
    ]);

  // 6. J2 as the module will report it.
  const j2Send = { steps: 2, step: 1, doing: "moving 5 TKNA from your receive address into your token account", landed: 0, transfer_sent: false, waiting: "0fc86cf4000000000000000000000000000000000000000000000000000044df" };
  const j2New = {
    state: "failed",
    problem: "The token transfer didn't go through: send not finished: step 1 of 2 (move 5 TKNA) is still waiting for a block after 1560 s, so the transfer was not sent.",
    send: j2Send,
  };
  const j2WantLine = "Not sent. Step 1 of 2 (moving 5 TKNA from your receive address into your token account) is still waiting for a block, so the transfer didn't go out. Nothing went to the recipient. Send again in a few minutes; it carries on from there.";
  check("0.23.8-G (6): J2 new module report is Not sent (wait), never NOT_SEEN_YET_LINE",
    [Logic.tokenSendNotSent(j2New), Logic.jobNotSeenYet(j2New), Logic.jobProblem(j2New, "It didn't go through"), Logic.problemIsWait(Logic.jobProblem(j2New, "It didn't go through"))],
    [true, false, j2WantLine, true]);

  // 7. Old tool's J2 log through the new module -> same result as 6, never NOT_SEEN_YET_LINE.
  const j2Old = {
    state: "failed",
    problem: "The token transfer didn't go through: not seen yet, still checking: 0fc86cf4… was sent and is in no block yet after 360 s.",
    send: j2Send,
  };
  check("0.23.8-G (7): J2 old tool log through new module still says Not sent, never NOT_SEEN_YET_LINE",
    [Logic.tokenSendNotSent(j2Old), Logic.jobNotSeenYet(j2Old), Logic.jobProblem(j2Old, "It didn't go through"), Logic.jobProblem(j2Old, "It didn't go through") !== Logic.NOT_SEEN_YET_LINE],
    [true, false, j2WantLine, true]);

  // 8. Transfer sent and unseen -> NOT_SEEN_YET_LINE; one-step unseen -> unchanged.
  const xferUnseen = {
    state: "failed",
    problem: "The token transfer didn't go through: not seen yet, still checking: aa…",
    send: { steps: 2, step: 2, doing: "the transfer", landed: 1, transfer_sent: true, waiting: "aaaa" },
  };
  const oneUnseen = { state: "failed", problem: "not seen yet, still checking: bb…", send: null };
  check("0.23.8-G (8): transfer sent and unseen keeps NOT_SEEN_YET_LINE; one-step unchanged",
    [
      Logic.jobNotSeenYet(xferUnseen),
      Logic.jobProblem(xferUnseen, "It didn't go through"),
      Logic.jobNotSeenYet(oneUnseen),
      Logic.jobProblem(oneUnseen, "It didn't go through"),
    ],
    [true, Logic.NOT_SEEN_YET_LINE, true, Logic.NOT_SEEN_YET_LINE]);

  // 9. Step 1 landed, step 2 refused -> Not sent: <cause> Step 1 of 2 landed. ..., problemIsWait false.
  const step2Refused = {
    state: "failed",
    problem: "The token transfer didn't go through: Public/7wx3 holds 5130000 LEZ, less than needed.",
    send: { steps: 2, step: 2, doing: "the transfer", landed: 1, transfer_sent: false, waiting: null },
  };
  const step2Line = Logic.jobProblem(step2Refused, "It didn't go through");
  check("0.23.8-G (9): step 1 landed, step 2 refused says Not sent with landed count and problemIsWait false",
    [step2Line, Logic.problemIsWait(step2Line)],
    ["Not sent: Public/7wx3 holds 5130000 LEZ, less than needed. Step 1 of 2 landed. Nothing went to the recipient. You can send again; it carries on from there.", false]);

  // 10. Job stopped while transfer waited -> NOT_SEEN_YET_LINE; same with "reverted" -> false.
  const stoppedWait = {
    state: "failed",
    problem: "The token transfer took too long and was stopped",
    send: { steps: 3, step: 3, doing: "the transfer", landed: 2, transfer_sent: true, waiting: "abab" },
  };
  const stoppedReverted = {
    state: "failed",
    problem: "The token transfer reverted: its fee was charged",
    send: { steps: 3, step: 3, doing: "the transfer", landed: 2, transfer_sent: true, waiting: "abab" },
  };
  check("0.23.8-G (10): job stopped while transfer waited follows NOT_SEEN_YET_LINE; reverted does not",
    [
      Logic.jobNotSeenYet(stoppedWait),
      Logic.jobProblem(stoppedWait, "It didn't go through"),
      Logic.jobNotSeenYet(stoppedReverted),
    ],
    [true, Logic.NOT_SEEN_YET_LINE, false]);

  // 10b. sendStillWaiting + activityLine not_sent sub-line.
  const nowS = 1_700_000_000;
  const toAcct = "Public/C6U81111111111111111111111111111111111111111";
  const waitingRow = { kind: "token_send", state: "sending", token: def, to: toAcct, at: nowS - 120 };
  const otherTok = { kind: "token_send", state: "sending", token: "OTHER111111111111111111111111111111111111111", to: toAcct, at: nowS - 120 };
  const otherTo = { kind: "token_send", state: "sending", token: def, to: "Public/D7V91111111111111111111111111111111111111111", at: nowS - 120 };
  const failedRow = { kind: "token_send", state: "failed", token: def, to: toAcct, at: nowS - 120 };
  const notSentRow = { kind: "token_send", state: "failed", not_sent: true, token: def, to: toAcct, at: nowS - 120 };
  const oldRow = { kind: "token_send", state: "sending", token: def, to: toAcct, at: nowS - 3600 };
  check("0.23.8-G (10b): sendStillWaiting and activityLine not_sent sub-line",
    [
      Logic.sendStillWaiting([waitingRow], def, toAcct, nowS) === waitingRow,
      Logic.sendStillWaiting([otherTok], def, toAcct, nowS),
      Logic.sendStillWaiting([otherTo], def, toAcct, nowS),
      Logic.sendStillWaiting([failedRow], def, toAcct, nowS),
      Logic.sendStillWaiting([notSentRow], def, toAcct, nowS),
      Logic.sendStillWaiting([oldRow], def, toAcct, nowS),
      activityLine(notSentRow, nowS * 1000).sub,
    ],
    [true, null, null, null, null, null, "not sent: a step before the transfer didn't finish"]);

  // 11. Wiring greps on Main.qml and cli/src/tokens.rs.
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const loopStart = tokensRs.indexOf("for (idx, step) in steps.iter().enumerate()");
  const loopSlice = loopStart >= 0 ? tokensRs.slice(loopStart, tokensRs.indexOf("last_tx.ok_or_else", loopStart)) : "";
  const prepCalls = (loopSlice.match(/land_prep_step\(/g) || []).length;
  const transferArm = loopSlice.slice(loopSlice.indexOf("SendStep::Transfer"));
  const uncoveredPos = transferArm.indexOf("transfer_not_covered(");
  const submitPos = transferArm.indexOf("submit_public_program_call(");
  check("0.23.8-G (11): Main.qml and cli/src/tokens.rs wiring",
    [
      qml.includes("Logic.tokenSendFee("),
      qml.includes("Logic.tokenSendRunningLine("),
      qml.includes("Logic.problemIsWait("),
      qml.includes("job.send = value.send"),
      qml.includes("Logic.sendStillWaiting("),
      prepCalls,
      uncoveredPos >= 0 && submitPos > uncoveredPos,
    ],
    [true, true, true, true, true, 3, true]);
}

// 0.23.9 HL round 1, Group A (F1): official testnet profile names the faucet endpoint and the module copy matches.
{
  const testnetProfile = JSON.parse(readFileSync(new URL("../networks/lez-testnet.json", import.meta.url), "utf8"));
  const moduleProfile = JSON.parse(readFileSync(new URL("../basecamp-module/rust-lib/network.json", import.meta.url), "utf8"));
  check("0.23.9-A (F1): lez-testnet and module network.json pin faucet_rpc",
    [testnetProfile.faucet_rpc, moduleProfile.faucet_rpc],
    ["https://lez.nameswallet.app/official", "https://lez.nameswallet.app/official"]);
}

// 0.23.9 HL round 1, Group B (F13): Main.qml wires registerHoldNote.
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("0.23.9-B (F13): Main.qml wires registerHoldNote",
    qml.includes("Logic.registerHoldNote(root.toolNow, root.feeQuote)"),
    true);
}

// 0.23.9 HL round 1, Group C (F2, F10, F20): followed sends, block/fee in done line, pay row matches pay_account.
{
  const Logic = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("0.23.9-C: activityRowOfJob finds row by job id or returns null",
    [Logic.activityRowOfJob([{ job: "a" }, { job: "b", state: "done" }], "b").state, Logic.activityRowOfJob([{ job: "a" }], "x")],
    ["done", null]);
  check("0.23.9-C: followedSendLine handles waiting, done, failed, and null",
    [
      Logic.followedSendLine("Your payment to jefdiesel", { state: "sending", follow: true }),
      Logic.followedSendLine("Your payment to jefdiesel", { state: "done", block: 15817, fee: { paid: "4432" } }),
      Logic.followedSendLine("Your payment to jefdiesel", { state: "failed", problem: "x reverted" }).state,
      Logic.followedSendLine("Your payment to jefdiesel", null),
    ],
    [
      { state: "waiting", line: Logic.NOT_SEEN_YET_LINE },
      { state: "done", line: "Your payment to jefdiesel done, in block 15817. Fee paid: 4,432." },
      "failed",
      { state: "waiting", line: Logic.NOT_SEEN_YET_LINE },
    ]);
  check("0.23.9-C: jobBlock reads paid in block, Transaction is included in block, value.block, empty",
    [
      Logic.jobBlock({ log_tail: "submitted ab\npaid in block 15820\nfee paid: 4432" }),
      Logic.jobBlock({ log_tail: "Transaction is included in block 7" }),
      Logic.jobBlock({ block: 3 }),
      Logic.jobBlock({}),
    ],
    ["15820", "7", "3", ""]);
  check("0.23.9-C: payDoneLine prints block and fee paid",
    Logic.payDoneLine("Your payment to 3qy6Eppo…ZJXJ4R", { log_tail: "paid in block 15820", fee: { paid: "4432" } }),
    "Your payment to 3qy6Eppo…ZJXJ4R done, in block 15820. Fee paid: 4,432.");
  const fromAcc = "Public/FLBC4VrQ12UDpbG2ArnRgcwrZTz5cabKbT9oY1M7BE2Z";
  const toAcc = "Public/3qy6Eppo111111111111111111111111111111ZJXJ4R";
  const payRow = activityLine({ kind: "pay", chain: "lez", name: "jefdiesel", from: fromAcc, amount: "1000", fee: { paid: "4432" }, state: "done", at: 1 }, 2000);
  const payAccRow = activityLine({ kind: "pay_account", chain: "lez", to: toAcc, from: fromAcc, amount: "1000", fee: { paid: "4432" }, state: "done", at: 1 }, 2000);
  check("0.23.9-C (F10): pay and pay_account rows format amount, from, and fee identically",
    [
      payRow.amount,
      payAccRow.amount,
      payRow.sub.includes("from your public account"),
      payAccRow.sub.includes("from your public account"),
      payRow.sub.includes("fee 4,432"),
      payAccRow.sub.includes("fee 4,432"),
    ],
    ["5,432", "5,432", true, true, true, true]);
  check("0.23.9-C: Main.qml wires followedSend timer and payDoneLine",
    [qml.includes("running: root.followedSend !== null"), qml.includes("Logic.payDoneLine(job.label, value)")],
    [true, true]);
}

// 0.23.9 HL round 1, Group D (F15, F6): immediate Send it feedback while resolving a name.
{
  const Logic = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("0.23.9-D (F6): payStartingLine names the recipient for names and is plain for accounts/keys",
    [
      Logic.payStartingLine("jefdiesel"),
      Logic.payStartingLine("Public/FLBC4VrQ12UDpbG2ArnRgcwrZTz5cabKbT9oY1M7BE2Z"),
      Logic.payStartingLine("00" + "ab".repeat(32)),
    ],
    ["Sending to jefdiesel: reading where it is paid…", "Sending…", "Sending…"]);
  check("0.23.9-D (F6): Main.qml paints payStarting before payName()",
    [
      qml.includes('if (payStarting !== "") return payStarting'),
      qml.includes("againAfter(50, function() { payName() })"),
      qml.includes("if (!retrying)"),
    ],
    [true, true, true]);
}

// 0.23.9 HL round 1, Group E (F7, F9, F4, F25, NEXT #2, #4): unread pace, after-send rereads,
// never show more than held, partial totals marked checking, unread main balance not primary Get LEZ.
{
  const Logic = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("0.23.9-E2: bridgeNetSoon restarts while unread accounts remain",
    qml.includes("Logic.assetsReading(root.bridgeNetView.shown).unread > 0"),
    true);
  const rereads = Logic.AFTER_SEND_REREADS_MS;
  const ascending = rereads.every((v, i) => i === 0 || v > rereads[i - 1]);
  const rereadCalls = (qml.match(/startAfterSendRereads\(\)/g) || []).length;
  const timerStart = qml.indexOf("id: afterSendRereadTimer");
  const timerSlice = timerStart >= 0 ? qml.slice(timerStart, timerStart + 700) : "";
  check("0.23.9-E3: after-send rereads schedule and wiring",
    [rereads.length, rereads[0], ascending, rereadCalls >= 3, timerSlice.includes("root.tickCliBalance()")],
    [7, 1000, true, true, true]);
  const holdRun = { definition: "T", before: "9955000000000000000000", amount: "30000000000000000000", own: false, ended: false };
  const holdDone = Object.assign({}, holdRun, { ended: true });
  check("0.23.9-E4 (F4): totalDuringSend caps running and ended totals without hiding lower readings",
    [
      Logic.totalDuringSend("9975000000000000000000", "T", holdRun),
      Logic.totalDuringSend("9945000000000000000000", "T", holdDone),
      Logic.totalDuringSend("9900000000000000000000", "T", holdDone),
      Logic.totalDuringSend("9975000000000000000000", "OTHER", holdRun),
      Logic.totalDuringSend("9975000000000000000000", "T", null),
    ],
    [
      "9955000000000000000000",
      "9925000000000000000000",
      "9900000000000000000000",
      "9975000000000000000000",
      "9975000000000000000000",
    ]);
  const partialIn = [
    { canonical: true, priv: false, definition: "T", amount: "9,945" },
    { canonical: true, priv: false, definition: "U", amount: "10" },
  ];
  const partialUnread = Logic.withPartialTotals(partialIn, { T: "Public/B" }, [{ account: "Public/A" }, { account: "Public/B", unread: true }]);
  const partialRead = Logic.withPartialTotals(partialIn, { T: "Public/B" }, [{ account: "Public/A" }, { account: "Public/B" }]);
  check("0.23.9-E4 (NEXT #2): withPartialTotals marks checking while token account is unread",
    [partialUnread[0].checking, partialUnread[1].checking, partialRead[0].checking, partialRead[0] === partialIn[0]],
    [true, undefined, undefined, true]);
  const twoPlaceBlocks = [
    {
      account: "Public/A",
      assets: [],
      canonical: [{ definition: "T", symbol: "TKNA", base: "9945000000000000000000", amount: "9,945", ata: "Public/ATA_T" }],
    },
    {
      account: "Public/B",
      assets: [],
      canonical: [{ definition: "T", symbol: "TKNA", base: "30000000000000000000", amount: "30" }],
    },
  ];
  const knownT = [{ definition: "T", symbol: "TKNA", name: "Token A", decimals: 18 }];
  const withHoldRows = Logic.assetRows(twoPlaceBlocks, knownT, [], "Public/A", null, [], false, holdRun);
  const noHoldRows = Logic.assetRows(twoPlaceBlocks, knownT, [], "Public/A", null, [], false, null);
  check("0.23.9-E4: assetRows caps merged two-place total with tokenHold",
    [withHoldRows[0].amount, noHoldRows[0].amount],
    ["9,955", "9,975"]);
  const assetNowLine = qml.split("\n").find((l) => l.includes("readonly property var assetRowsNow:")) || "";
  const sendFromLine = qml.split("\n").find((l) => l.includes("readonly property var sendFromRows:")) || "";
  check("0.23.9-E4: Main.qml wires tokenHold and withPartialTotals",
    [assetNowLine.includes("root.tokenHold"), assetNowLine.includes("Logic.withPartialTotals("), sendFromLine.includes("tokenHold")],
    [true, true, true]);
  const unreadBal = Logic.walletHeaderBalance("0.4", "Public/M", { read: { accounts: [{ account: "Public/M", found: false, unread: true, native: "0" }] } }, null, null);
  check("0.23.9-E5 (F25): unread main account returns null and never highlights Get LEZ",
    [unreadBal, Logic.getLezIsPrimary(unreadBal, { public_transfer: { about: "4432", at_most: "8000" } })],
    [null, false]);
}

// 0.23.9 HL round 1, Group F (F3): "Not used on the chain yet" uses Assets found/unread, not 0 LEZ.
{
  const Logic = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("0.23.9-F (F3): accountFound distinguishes found, not found, unread, and missing",
    [
      Logic.accountFound([{ account: "Public/A", found: true }], "A"),
      Logic.accountFound([{ account: "Public/A", found: false }], "Public/A"),
      Logic.accountFound([{ account: "Public/A", found: false, unread: true }], "A"),
      Logic.accountFound([{ account: "Public/A", found: true }], "B"),
    ],
    [true, false, null, null]);
  const ACC = "Public/FLBC4VrQ12UDpbG2ArnRgcwrZTz5cabKbT9oY1M7BE2Z";
  const KEY = "00" + "ab".repeat(32);
  const accts = [{ account: ACC, kind: "public", balance: "0", public_key: KEY }];
  check("0.23.9-F (F3): publicReceivingKey suppresses note when found or unread, keeps it for false or undefined",
    [
      Logic.publicReceivingKey(accts, ACC, "0", true),
      Logic.publicReceivingKey(accts, ACC, "0", null),
      Logic.publicReceivingKey(accts, ACC, "0", false),
      Logic.publicReceivingKey(accts, ACC, "0"),
    ],
    ["", "", KEY, KEY]);
  // (Receive on LEZ 0.4 asks it inside Logic.receiveOffer.)
  check("0.23.9-F (F3): Main.qml wires Logic.accountFound in all three callers",
    (qml.match(/Logic\.accountFound\(/g) || []).length,
    3);
}

// Receive on LEZ 0.4 gives a new account's initial key, whose first payment the address can't take: every
// string its main Copy and its QR code can hold is read by Send as that same account.
{
  const L = await import("./qml/logic.mjs");
  const Q = await import("./qml/qr.mjs");
  const key = "00" + "07".repeat(32), otherKey = "00" + "08".repeat(32), id = L.keyAccountId(key), ACC = "Public/" + id;
  const def = "9ANdXnWBPygeh3mJEDqAtk2AHG6uzZATeyUNyfvZBRVJ";
  const rows = { used: [{ account: ACC, found: true }], new: [{ account: ACC, found: false }], unread: [{ account: ACC, found: false, unread: true }], unlisted: [{ account: "Public/" + def, found: true }], none: null };
  const offer = (r, k, t) => L.receiveOffer(ACC, k, rows[r], t || "");
  check("Receive: new gives the key, used and not known give the address; the code holds what the phone app reads",
    ["new", "used", "unread", "unlisted", "none"].map((r) => { const o = offer(r, key); return [o.state, o.main, o.mainIsKey, o.qr]; }),
    [["new", key, true, ACC + " " + key], ["used", ACC, false, ACC], ...Array(3).fill(["unknown", ACC, false, ACC + " " + key])]);
  check("Receive: no key, or another account's, is never given out, and the page says the address alone won't do",
    ["", otherKey, "ab".repeat(32)].map((k) => { const o = offer("new", k); return [o.main, o.mainIsKey, o.key, o.qr, o.line.includes("the address alone won't do")]; }), Array(3).fill([ACC, false, "", "", true]));
  check("Receive: a used account has no line to read; not known says so, not that it is new",
    [offer("used", key).line, /can't tell yet/.test(offer("none", key).line), /is new on LEZ,/.test(offer("none", key).line)], ["", true, false]);
  check("Receive: only a used account's address is said to do wherever an address is asked for",
    [offer("new", key), offer("new", ""), offer("none", key), offer("used", key), offer("new", key, def)].map((o) => o.copied),
    ["Copied. Give it to whoever pays you first.", "Copied.", "Copied.", ...Array(2).fill("Copied. Paste it where you're asked for your address.")]);
  check("Receive: the first payment read turns the page to the address", [offer("new", key).main, offer("used", key).main], [key, ACC]);
  check("Receive: nothing for a private or empty account", ["", "Private/" + id + "x", "Public/nope"].map((a) => { const o = L.receiveOffer(a, key, rows.new, ""); return o.main + o.qr; }), ["", "", ""]);
  // The phone app's scanner (its app/index.html, parseScan, 0.5.70).
  const phone = /^(?:Public\/)?([1-9A-HJ-NP-Za-km-z]{32,44})(?: ([0-9a-fA-F]{64}|[0-9a-fA-F]{66}))?$/;
  const wrong = [], seen = new Set();
  for (const r of Object.keys(rows)) for (const k of [key, key.toUpperCase(), "", otherKey, "ab".repeat(32)]) {
    const o = offer(r, k);
    for (const t of [o.main, o.qr].filter(Boolean)) {
      seen.add(t);
      const p = L.parseRecipient(t, { acceptBarePublic: true });
      if (p.publicAccount !== ACC || p.error) wrong.push(["Send", r, k, t]);
    }
    if (o.main === "" || (o.qr !== "" && (phone.exec(o.qr) || [])[1] !== id)) wrong.push(["phone", r, k, o.qr]);
    if (o.qr !== "" && Q.qrRows(o.qr) === null) wrong.push(["code", r, k, o.qr]);
    // The address is given as enough only for an account the chain has.
    if (r !== "used" && o.line === "") wrong.push(["said", r, k]);
  }
  check("Receive: every main Copy and code is read by Send, and every code by the phone, as this account", [wrong, seen.size], [[], 3]);
  const tok = offer("new", key, def);
  check("Receive a token: its address and its own code, both read by a send of that token; the code is not for LEZ",
    [tok.main, tok.qr, tok.key, L.tokenToProblem(tok.main, def), L.tokenToProblem(tok.qr, def), L.parseRecipient(tok.qr, { token: def }).publicAccount, L.parseRecipient(tok.qr).kind, phone.test(tok.qr)],
    [ACC, "lez:" + id + "?token=" + def, "", "", "", ACC, "invalid", false]);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const card = qml.slice(qml.indexOf("id: receive04\n"), qml.indexOf("id: receivePublicCard"));
  check("Main.qml: the card gives out only what receiveOffer says, and reads on by the tick that is there",
    [(card.match(/root\.copy\([^)]*\)/g) || []).filter((c) => !/heldReceive|modelData/.test(c)),
     qml.includes("Qr.qrRows(receiveGives.qr)"), qml.includes("onReceive04OnViewChanged: if (receive04OnView) loadBridgeNet()"), qml.includes('walletNet === "0.4" && (bridgeNetOnView || receive04OnView)')],
    [["root.copy(root.receiveGives.main, receive04.mainWhat)", 'root.copy(root.receiveGives.qr, "The payment code")', 'root.copy(root.receiveGives.key, "Initial key")', 'root.copy(root.receiveAccount04, "Your account")', 'root.copy(root.receiveGives.key, "Initial key")'], true, true, true]);
  // Every other Copy of the person's own account gives what Receive's main Copy gives, and says why.
  const other = "Public/" + L.keyAccountId(otherKey), mine = [{ account: ACC, kind: "public", balance: "0", public_key: key }, { account: other, kind: "public", balance: "0", public_key: otherKey }];
  const own = (r, a, list, net) => L.ownAccountCopy(a || ACC, list === undefined ? mine : list, null, rows[r], net || "0.4");
  const differs = [];
  for (const r of Object.keys(rows)) for (const list of [mine, null]) {
    const o = own(r, ACC, list), main = offer(r, list ? key : "").main, p = L.parseRecipient(o.text, { acceptBarePublic: true });
    if (o.text !== main || p.publicAccount !== ACC || p.error || (r === "used") !== (o.line === "")) differs.push([r, list, o]);
  }
  check("Copy of an own account: the same as Receive's main Copy, said unless the account is used", differs, []);
  check("Copy of an own account: a new one's line says it's the key, and one with no key that the address won't do",
    [/^Copied your initial key, not your address\..*first payment needs the key/.test(own("new").line), /can't take the first LEZ payment/.test(own("new", ACC, null).line), /can't tell yet.*Copy initial key\.$/.test(own("none").line), /Copy initial key/.test(own("none", ACC, null).line)], [true, true, true, false]);
  check("Copy of an own account: another account of the wallet gets its own key",
    L.ownAccountCopy(other, mine, null, [{ account: other, found: false }], "0.4").text, otherKey);
  check("Copy of an own account: as before for a used one, one that holds LEZ before the read is in, a private one and LEZ 0.3",
    [own("used"), own("none", ACC, [Object.assign({}, mine[0], { balance: "5" })]), own("new", "Private/x"), own("new", ACC, mine, "0.3")].map((o) => [o.text, o.line]),
    [[ACC, ""], [ACC, ""], ["Private/x", ""], [ACC, ""]]);
  const bare = qml.split("\n").filter((l) => /root\.copy\((root\.walletAddress|tokRow\.modelData\.account|walletAcctRow\.modelData\.account|accountRow\.modelData\.account),/.test(l)).length;
  check("Main.qml: no Copy gives the plain address of an own account past copyOwn, and each says it where it was pressed",
    [bare, (qml.match(/root\.copyOwn\(/g) || []).length, [...qml.matchAll(/OwnCopyLine \{ at: "([a-z]+)/g)].map((m) => m[1]).sort(), (qml.match(/^ +ownAt: /gm) || []).length, qml.includes("if (modelData.lez && !modelData.watched && !modelData.viewOnly)"), qml.includes("OwnCopyLine { at: accountPage.row")],
    [0, 6, ["account", "asset", "details", "oldpublic", "setting", "start"], 3, true, true]);
  check("Receive: the address beside the key is told apart from the key: LEZ after the first payment, other tokens already (not on a bridge's network, whose tokens are refused there)",
    [/Use it for tokens/.test(card), card.includes('root.ethBridgeHere ? "After that, use it for LEZ and every other token." : "Other tokens, such as NAMES, can come to this address already. After the first payment, LEZ can too."')], [false, true]);
}

// 0.23.9 HL round 1, Group G (F5): narrow Assets rows hide chip, keep gear, add Copy address in opened row.
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("0.23.9-G (F5): Main.qml wires narrow Assets row chip hiding and Copy address action",
    [
      qml.includes('tokRow.modelData.short !== "" && !root.narrowContent'),
      qml.includes("visible: root.narrowContent && tokRow.modelData.copyable"),
    ],
    [true, true]);
}

// 0.23.9 HL round 1, Group H (F19, F21, F22, NEXT #1): Send copy fixes.
{
  const Logic = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const step1 = Logic.tokenSendRunningLine("Sending 30 TKNA to X", 30, "0.4", {
    steps: 2,
    step: 1,
    doing: "moving 30 TKNA (30000000000000000000 base units) from your receive address into your token account",
  }, true);
  const step3 = Logic.tokenSendRunningLine("Sending 30 TKNA to X", 30, "0.4", {
    steps: 3,
    step: 3,
    doing: "the transfer",
  }, true);
  const stepMin = Logic.tokenSendRunningLine("Sending 30 TKNA to X", 130, "0.4", {
    steps: 3,
    step: 3,
    doing: "the transfer",
  }, true);
  check("0.23.9-H (F19, NEXT #1): step line strips base units, says sending the transfer on last step, and min in all so far",
    [
      step1.includes("moving 30 TKNA from your receive address"),
      step1.includes("base units"),
      step3.endsWith("step 3 of 3, sending the transfer."),
      step3.includes("goes out once"),
      stepMin.includes("2 min in all so far"),
    ],
    [true, false, true, false, true]);
  check("0.23.9-H (F22): tokenToNameLine names the token receive address and Main.qml wires it",
    [
      Logic.tokenToNameLine({ name: "jefdiesel", account: "3qy6Eppo111111111111111111111111111111ZJXJ4R", state: "ok" }, "TKNA"),
      qml.includes("Logic.tokenToNameLine(root.sendNameAccount"),
      qml.includes('label: root.sendKind === "token" ? "Goes to" : "Its account"'),
    ],
    ["jefdiesel's TKNA receive address (made for its account 3qy6Ep…XJ4R)", true, true]);
}

// 0.23.9 HL round 1, Group J (F11, F12, F14, F17, F18, F23, F24): small fixes.
{
  const Logic = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("0.23.9-J (F11): Activity Refresh shows Reading… while loading",
    qml.includes('root.activityReading || root.chainReading ? "Reading…" : "Refresh"'),
    true);
  const MAIN = "Public/MAIN1111111111111111111111111111111111111";
  const ATA_TKNA = "Public/ATA11111111111111111111111111111111111111";
  const TA_ACORN = "Public/TAC11111111111111111111111111111111111111";
  const tabs = Logic.receiveTabs(
    [{ definition: "DEF_ACORN", name: "Acorn", account: TA_ACORN, state: "ready" }],
    [{ canonical: true, older: false, priv: false, watched: false, viewOnly: false, definition: "DEF_TKNA", symbol: "TKNA", amount: "10", account: MAIN, ata: ATA_TKNA, asset: { base: "10000000000000000000" } }],
    MAIN,
    [{ definition: "DEF_TKNA", symbol: "TKNA", decimals: 18 }],
  );
  check("0.23.9-J (F12): receiveTabs adds a tab for held profile token and uses its receive address (ATA)",
    tabs.map((t) => [t.definition, t.symbol, t.address]),
    [["DEF_ACORN", "Acorn", TA_ACORN], ["DEF_TKNA", "TKNA", ATA_TKNA]]);
  check("0.23.9-J (F17, F23): Tab hover uses border instead of fill",
    [qml.includes('color: tab.current ? root.raised : "transparent"'), qml.includes('border.color: tabArea.containsMouse ? root.line : "transparent"')],
    [true, true]);
  check("0.23.9-J (F18): scrollToShow scrolls below-the-fold review card into view and clamps",
    [
      Logic.scrollToShow(900, 300, 0, 700, 1400, 12),
      Logic.scrollToShow(100, 200, 50, 700, 1400, 12),
      Logic.scrollToShow(1200, 300, 0, 700, 1400, 12),
      qml.includes("Logic.scrollToShow("),
    ],
    [512, 50, 700, true]);
  check("0.23.9-J (F24b): shortDecimal truncates to 6 places, never rounds up, drops trailing zeros",
    [
      Logic.shortDecimal("0.981274666443888664", 6),
      Logic.shortDecimal("496.5373", 6),
      Logic.shortDecimal("1.000000001", 6),
      Logic.swapQuoteLines({ pay_shown: "1.000000001 TKNA", get_shown: "0.981274666443888664 wLEZ", min_shown: "0.971461919779449777 wLEZ", fee_shown: "0.3%", impact_shown: "0.1%" }).slice(0, 3).map((l) => l.value),
    ],
    ["0.981274", "496.5373", "1", ["1 TKNA", "0.981274 wLEZ", "0.971461 wLEZ (1% price move allowed)"]]);
  check("0.23.9-J (F24c, F14): Swap pools copy and network fee note",
    [
      qml.includes("any two tokens can have a pool"),
      qml.includes("Plus a network fee in LEZ, paid from your main account."),
    ],
    [true, true]);
  // 0.23.9-I (F8): a name whose public account isn't on chain yet says so at Review and disables Send it.
  const newRes = Logic.sendNameResolved("names", { account: "EfVaSp", seen: false }, { publicLez: true, ownAccounts: [{ account: "Public/OTHER" }] });
  const withKeyRes = Logic.sendNameResolved("withpay", { account: "EfVaSp", seen: false, payment_address: "lezpay:EfVaSp+00aa" }, { publicLez: true, ownAccounts: [] });
  const ownRes = Logic.sendNameResolved("mine", { account: "EfVaSp", seen: false }, { publicLez: true, ownAccounts: [{ account: "Public/EfVaSp" }] });
  const tokRes = Logic.sendNameResolved("names", { account: "EfVaSp", seen: false }, { publicLez: false, ownAccounts: [] });
  const seenRes = Logic.sendNameResolved("jefdiesel", { account: "7tMz", seen: true }, { publicLez: true, ownAccounts: [] });
  const oldModRes = Logic.sendNameResolved("jefdiesel", { account: "7tMz" }, { publicLez: true, ownAccounts: [] });
  check("0.23.9-I (F8): sendNameResolved flags unseen public LEZ accounts as 'new', passes seen/pay-key/own/token/older-module",
    [newRes.state, withKeyRes.state, ownRes.state, tokRes.state, seenRes.state, oldModRes.state],
    ["new", "ok", "ok", "ok", "ok", "ok"]);
  check("0.23.9-I (F8): sendNameAccountLine explains 'new' state and Main.qml wires sendNameResolved",
    [
      Logic.sendNameAccountLine(newRes),
      qml.includes("Logic.sendNameResolved(name, found,"),
      qml.includes('root.sendNameAccount.state === "ok"'),
    ],
    [
      "This name's account is new on LEZ: it can't be paid by name yet. Ask for its initial key (66 characters starting 00) and paste that instead.",
      true,
      true,
    ]);
}

// 0.23.9 R2 B1: a commitment counts as "on the chain" only when the chain shows it (`landed: true`).
{
  const Logic = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const follow = { name: "hlr2114511", at: 1000 };
  check("0.23.9-B1: commitFollowState requires landed (or myNames) for 'found'; unlanded waits while window open and is 'lost' once closed",
    [
      Logic.commitFollowState(follow, [{ name: "hlr2114511", landed: false, may_land: true }], [], 1000 + 60000),
      Logic.commitFollowState(follow, [{ name: "hlr2114511", landed: false, may_land: false }], [], 1000 + 20000),
      Logic.commitFollowState(follow, [{ name: "hlr2114511", landed: true, may_land: false }], [], 1000 + 20000),
      Logic.commitFollowState(follow, [{ name: "hlr2114511", landed: false, may_land: false }], [{ name: "hlr2114511" }], 1000 + 20000),
    ],
    ["waiting", "lost", "found", "found"]);
  check("0.23.9-B1: pendingCommitLanded and pendingCommitBlocksRegister follow landed/may_land and Main.qml wires them",
    [
      Logic.pendingCommitLanded([{ name: "a", landed: false, may_land: true }], "a"),
      Logic.pendingCommitLanded([{ name: "a", landed: true, may_land: false }], "a"),
      Logic.pendingCommitBlocksRegister([{ name: "a", landed: false, may_land: true }], "a"),
      Logic.pendingCommitBlocksRegister([{ name: "a", landed: false, may_land: false }], "a"),
      Logic.pendingCommitBlocksRegister([{ name: "a", landed: true, may_land: false }], "a"),
      qml.includes("Logic.pendingCommitBlocksRegister(root.pendingNames, root.missing)"),
      qml.includes("Logic.pendingCommitLanded(root.pendingNames, root.missing)"),
    ],
    [false, true, true, false, true, true, true]);
}

// 0.23.9 R2 J-b: pool Check works out fee hold in LEZ with commas and blocks Add when short.
{
  const Logic = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const shortPlan = {
    name_a: "TKNB", name_b: "wLEZ", shown_a: "2 TKNB", shown_b: "1 wLEZ",
    lp_minted: "100", share_of_new: "0.01%",
    fee_about: "11698248", fee_hold: "38299401", fee_payer_balance: "35007011", fee_covered: false,
  };
  const okPlan = Object.assign({}, shortPlan, { fee_payer_balance: "45000000", fee_covered: true });
  const lines = Logic.poolPlanLines(shortPlan, "add", "TKNB", "wLEZ", "2", "1");
  const feeRow = lines.find(l => l.label === "Network fee");
  const shortCheck = Logic.poolFeeShortfall(shortPlan, null);
  const okCheck = Logic.poolFeeShortfall(okPlan, null);
  check("0.23.9-J-b: poolPlanLines shows fee hold with commas, poolFeeShortfall blocks short account, Main.qml disables Add",
    [
      lines.find(l => l.label === "You put in").value,
      feeRow ? feeRow.value : "",
      shortCheck.enough,
      shortCheck.line,
      okCheck.enough,
      qml.includes("Logic.poolFeeShortfall(root.poolPlan, root.cliPublic)"),
      qml.includes("enabledNow: root.poolJob === null && poolPlanCard.feeCheck.enough"),
    ],
    [
      "2 TKNB and 1 wLEZ",
      "about 11,698,248 LEZ (holds about 38,299,401 LEZ while this runs)",
      false,
      "Needs about 38,299,401 LEZ held for fees; your main account has 35,007,011 LEZ.",
      true,
      true,
      true,
    ]);
}

// 0.23.9 R2 D-a: Send it stays disabled across payName()'s busy retries until boardJob starts or errors.
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("0.23.9-D-a: sendConfirm guards re-entry and payName keeps payStarting set while retrying",
    [
      !qml.includes('finally { payStarting = "" }'),
      qml.includes("retrying = true"),
      qml.includes("if (!retrying)\n                payStarting = \"\""),
      qml.includes("if (!Logic.sendCanConfirm(sendingLine(),"),
    ],
    [true, true, true, true]);
}

// 0.23.9 R2 I-a: Send it is truly disabled (enabled: live on Action + sendCanConfirm in button and sendConfirm) when a name's account is new on LEZ.
{
  const Logic = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("0.23.9-I-a: sendCanConfirm blocks 'new'/'reading'/'none'/'unknown' names and allows 'ok'/account/chain",
    [
      Logic.sendCanConfirm("", "lez", { name: "names", account: "EfVaSp", state: "new" }, true, null),
      Logic.sendCanConfirm("", "lez", { name: "names", account: "", state: "reading" }, true, null),
      Logic.sendCanConfirm("", "lez", { name: "names", account: "", state: "none" }, true, null),
      Logic.sendCanConfirm("", "lez", { name: "names", account: "", state: "unknown" }, true, null),
      Logic.sendCanConfirm("", "lez", { name: "jefdiesel", account: "7tMz", state: "ok" }, true, null),
      Logic.sendCanConfirm("Sending…", "lez", { name: "jefdiesel", account: "7tMz", state: "ok" }, true, null),
      Logic.sendCanConfirm("", "lez", null, true, null),
      Logic.sendCanConfirm("", "chain", { name: "names", account: "", state: "new" }, false, null),
    ],
    [false, false, false, false, true, false, true, true]);
  check("0.23.9-I-a: Action binds enabled: live and Review wires sendCanConfirm + Paste an initial key",
    [
      qml.includes("readonly property bool live: enabledNow && !(changes && root.busy)\n        enabled: live"),
      qml.includes("enabledNow: Logic.sendCanConfirm(root.sendingLine(), root.sendKind, root.sendNameAccount,"),
      qml.includes('label: "Paste an initial key"'),
    ],
    [true, true, true]);
}

// 0.23.9 R2 B-c: top line clears stale Step 1 of 2 notice once the name is in myNames.
{
  const Logic = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("0.23.9-B-c: staleStep1NoticeFinished detects finished name in top banner and Main.qml clears it in loadMine",
    [
      Logic.staleStep1NoticeFinished("Step 1 of 2 sent for hlr2123546 (1 year). A public commit waits 5 minutes; step 2 then goes out by itself while Names is open. Names shows it.", [{ name: "hlr2123546" }]),
      Logic.staleStep1NoticeFinished("Step 1 of 2 for hlr2123546 is on the chain. Step 2 goes out by itself; Names shows when it finishes.", [{ name: "hlr2123546" }]),
      Logic.staleStep1NoticeFinished("Step 1 of 2 sent for othername (1 year). …", [{ name: "hlr2123546" }]),
      Logic.staleStep1NoticeFinished("hlr2123546 is yours.", [{ name: "hlr2123546" }]),
      qml.includes("Logic.staleStep1NoticeFinished(notice, myNames)"),
    ],
    ["hlr2123546", "hlr2123546", "", "", true]);
}

// 0.23.9 R2 E-b: reveal, swap and pool trigger immediate balance rereads as after a send.
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const swapFn = qml.slice(qml.indexOf("function swapCheckJob()"), qml.indexOf("property var pools:"));
  const poolFn = qml.slice(qml.indexOf("function poolCheckJob()"), qml.indexOf("function poolCheckJob()") + 1600);
  const revealFn = qml.slice(qml.indexOf("function revealDue()"), qml.indexOf("property real revealAskedAt:"));
  check("0.23.9-E-b: swapCheckJob, poolCheckJob and revealDue call startAfterSendRereads and loadCliBalance",
    [
      swapFn.includes("startAfterSendRereads()") && swapFn.includes("loadCliBalance()"),
      poolFn.includes("startAfterSendRereads()") && poolFn.includes("loadCliBalance()"),
      revealFn.includes("startAfterSendRereads()") && revealFn.includes("loadCliBalance()"),
    ],
    [true, true, true]);
}

// 0.23.9 R2 J-a: too-small swap error in tokens, single StatusLine text, and network fee figure before Swap.
{
  const Logic = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const namesTok = { symbol: "NAMES", decimals: 6 };
  const wlezTok = { symbol: "wLEZ", decimals: 0 };
  check("0.23.9-J-a: swapProblemMessage strips CLI prefix and shows too-small errors in tokens",
    [
      Logic.swapProblemMessage("The names CLI failed: Error: input amount 10000000 is too small to produce any output", namesTok, wlezTok),
      Logic.swapProblemMessage("The names CLI failed: Error: 10 NAMES is too small for this pool: it would get less than 1 wLEZ. Try at least 1,000 NAMES.", namesTok, wlezTok),
    ],
    [
      "10 NAMES is too small for this pool: it would get less than 1 wLEZ.",
      "10 NAMES is too small for this pool: it would get less than 1 wLEZ. Try at least 1,000 NAMES.",
    ]);
  check("0.23.9-J-a: swapNetworkFeeLine formats quote fee or feeQuote fallback and returns empty without data",
    [
      Logic.swapNetworkFeeLine({ network_fee_about: "4810000", network_fee_at_most: "16210000" }, null, null),
      Logic.swapNetworkFeeLine({ mode: "swap" }, { base_fee_exec: 8, base_fee_stor: 8, next_base_fee_exec_ceiling: 9, next_base_fee_stor_ceiling: 9 }, { bare: true }),
      Logic.swapNetworkFeeLine(null, null, null),
    ],
    [
      "Network fee: about 4,810,000 LEZ (holds up to 16,210,000 LEZ while this runs), paid from your main account.",
      "Network fee: about 4,809,280 LEZ (holds up to 16,210,440 LEZ while this runs), paid from your main account.",
      "",
    ]);
  check("0.23.9-J-a: Swap uses StatusLine.line (no duplicate text) and swapNetworkFeeLine",
    [
      qml.includes('property string line: ""'),
      qml.includes('text: statusLine.line !== "" ? statusLine.line : statusLine.text'),
      qml.includes('line: root.swapProblem'),
      qml.includes('line: "This swap moves the pool\'s price a lot: you get noticeably less per token than the pool\'s current price."'),
      qml.includes("Logic.swapNetworkFeeLine(root.swapQuote, root.feeQuote, root.toolNow)"),
    ],
    [true, true, true, true, true]);
}

// 0.23.9 R2 H-b: thousands separators in token send step lines + split explanation on Review and while sending.
{
  const Logic = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const known = [{ definition: "F21hegrubm5UKSFQ8MienJXEqMrHL4J46GZUy9MBXEnk", symbol: "NAMES", name: "Names", decimals: 0 }];
  const places = {
    definition: "F21hegrubm5UKSFQ8MienJXEqMrHL4J46GZUy9MBXEnk",
    symbol: "NAMES",
    total: "69410000000",
    autoBalance: "69410000000",
    tokenAccount: "DCU7w4xxxxxxxxxxxxxxxxxxxxxxxxxxxxhf9z",
    tokenAccountBalance: "200",
    ata: "9rkoj4xxxxxxxxxxxxxxxxxxxxxxxxxxxxLrUe",
    ataBalance: "69409999800",
    otherAccounts: [],
    places: [],
  };
  const plan1m = Logic.tokenSendPlan(places, "1000000", known);
  const plan100 = Logic.tokenSendPlan(places, "100", known);
  const split = "Your token account holds 200 NAMES; moving 999,800 more from your receive address, then sending 1,000,000.";
  check("0.23.9-H-b: tokenSendPlan produces splitNote on partial top-up and Main.qml shows it on Review",
    [
      plan1m.splitNote,
      plan100.splitNote,
      qml.includes("root.sendTokenPlan().splitNote"),
    ],
    [split, "", true]);
  check("0.23.9-H-b: tokenSendRunningLine shows split explanation and groups ungrouped tool step amounts",
    [
      Logic.tokenSendRunningLine("Sending 1,000,000 NAMES", 20, "0.4", {
        steps: 2, step: 1,
        doing: "moving 999,800 NAMES from your receive address into your token account",
        split: split,
        transfer_sent: false,
      }, true),
      Logic.tokenSendRunningLine("Sending 1,000,000 NAMES", 20, "0.4", {
        steps: 2, step: 1,
        doing: "moving 999800 NAMES (999800 base units) from your receive address into your token account",
        transfer_sent: false,
      }, true),
    ],
    [
      "Sending 1,000,000 NAMES: step 1 of 2 — " + split + " Waiting for its block. The transfer goes out once this lands.",
      "Sending 1,000,000 NAMES: step 1 of 2, moving 999,800 NAMES from your receive address into your token account. Waiting for its block. The transfer goes out once this lands.",
    ]);
}

// 0.23.9 R2 G-a: at 390 wide (narrowContent), Assets rows reserve title width, scale down amount/badge, and drop empty gear spacer.
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const tokLine = qml.slice(qml.indexOf("id: tokLine"), qml.indexOf("// The gear, opened."));
  check("0.23.9-G-a: narrow Assets rows keep LEZ title and long amounts separated without overlap",
    [
      tokLine.includes("Layout.minimumWidth: root.narrowContent ? 56 : 0"),
      tokLine.includes("clip: true"),
      tokLine.includes("root.narrowContent ? root.px(15) : root.px(18)"),
      tokLine.includes("visible: tokRow.hasGear || !root.narrowContent"),
      tokLine.includes("Layout.maximumWidth: root.narrowContent ? Math.max(0, tokLine.width - (tokRow.hasGear ? 148 : 108)) : tokLine.width * 0.5"),
    ],
    [true, true, true, true, true]);
}

// Names Remote: a phone paired by QR code (docs/remote/REMOTE-V1.md).
{
  const Logic = await import("./qml/logic.mjs");
  const app = "phone:0123456789abcdef"
  check("phone: only phone:<16 hex> is a phone", [app, "phone:", "phone:0123", "names_ui", "phone:0123456789ABCDEF", app + "\n"].map(Logic.isPhoneApp), [true, false, false, false, false, false])
  check("phone: named, and always marked as a phone",
    [Logic.phoneLabel("Pixel 8"), Logic.phoneLabel(""), Logic.phoneLabel("Names\nWallet"), Logic.phoneLabel("x".repeat(60)).length, Logic.appLabel(app)],
    ["Pixel 8 (your phone)", "Your phone", "Names Wallet (your phone)", 53, "Your phone"])
  check("phone: its name from the paired phones, else from its request",
    [Logic.phoneShown(app, [{ id: "0123456789abcdef", name: "Pixel 8" }], []), Logic.phoneShown(app, [], [{ app, phone_name: "Old" }]), Logic.phoneShown(app, null, null)],
    ["Pixel 8 (your phone)", "Old (your phone)", "Your phone"])
  {
    const two = [{ id: "0123456789abcdef", name: "Pixel 8" }, { id: "fedcba9876543210", name: "pixel  8" }, { id: "aaaabbbbccccdddd", name: "Old" }]
    check("phone: two of the same name show the start of their keys",
      [two.map(p => Logic.phoneNamed(p, two)), Logic.phoneShown(app, two, []), Logic.phoneShown(app, two.slice(0, 1), [])],
      [["Pixel 8 (your phone), key 0123 4567", "pixel 8 (your phone), key fedc ba98", "Old (your phone)"], "Pixel 8 (your phone), key 0123 4567", "Pixel 8 (your phone)"])
  }
  check("phone: answering its request never goes back to an app", [Logic.returnApp({ app, app_about: { window: "tips_ui" } }, 0), Logic.returnApp({ app: "tips_ui", app_about: { window: "tips_ui" } }, 0)], ["", "tips_ui"])
  check("phone: which part of Settings shows",
    [Logic.phonePart(null, null), Logic.phonePart({ messages_on: false, phones: [] }, null), Logic.phonePart({ messages_on: true, phones: [] }, null), Logic.phonePart({ messages_on: true, phones: [{}] }, null),
     Logic.phonePart({ messages_on: true, offer: { expires: 1 }, phones: [] }, { qr: "x" }), Logic.phonePart({ messages_on: true, offer: { expires: 1 }, phones: [] }, null), Logic.phonePart({ messages_on: true, waiting: { id: "a" }, phones: [{}] }, null)],
    ["reading", "off", "none", "phones", "code", "none", "waiting"])
  check("phone: how long the code works", [Logic.phoneCodeLine(600000, 0), Logic.phoneCodeLine(30000, 0), Logic.phoneCodeLine(1, 5)],
    ["Works for 10 more minutes, for one phone.", "Works for 1 more minute, for one phone.", "This code has ended. Make a new one."])
  check("phone: the six digits, zeros kept", [Logic.phoneDigits("004201"), Logic.phoneDigits("4201"), Logic.phoneDigits(null)], ["004 201", "", ""])
  check("phone: accounts go only with See balances", [JSON.parse(Logic.phoneOptions(false, true, ["Public/a"])), JSON.parse(Logic.phoneOptions(true, false, ["Public/a"]))],
    [{ read: false, ask: true, accounts: [] }, { read: true, ask: false, accounts: ["Public/a"] }])
  check("phone: at most 8 accounts, a tick taken back", [Logic.phoneAccountToggled(["a"], "a"), Logic.phoneAccountToggled("abcdefgh".split(""), "z").length, Logic.phoneAccountToggled([], "a")], [[], 8, ["a"]])
  check("phone: See balances needs an account", [Logic.phoneChoiceWhy(true, []), Logic.phoneChoiceWhy(true, ["a"]), Logic.phoneChoiceWhy(false, [])], ["Choose at least one account it may see.", "", ""])
  check("phone: what it may do, in a line",
    [{ read: true, ask: true, accounts: ["a"] }, { read: true, accounts: ["a", "b"] }, { ask: true }, {}, { paused: true, ask: true }].map(Logic.phoneCanLine),
    ["Sees the balance of 1 account, and asks for payments you approve here.", "Sees the balance of 2 accounts.", "Asks for payments you approve here.", "Connected; allowed nothing yet.", "Paused: everything it asks is refused."])
  const key = "00c3b6b9fdc006ef7f069b42b876fdea0dd30acfbc5d004097bf8606bc05c25392"
  check("a payment by initial key shows the account it pays",
    [Logic.paysTo({ destination: key, pays_account: "Public/abc" }), Logic.paysTo({ destination: "jef" }), Logic.paysKeyLine({ destination: key, pays_account: "Public/abc" }).includes("00c3b6b9…05c25392"), Logic.paysKeyLine({ destination: "jef" })],
    ["Public/abc", "jef", true, ""])
  const { readFileSync } = await import("node:fs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const calls = ["remote_status", "remote_pair_start", "remote_pair_cancel", "remote_pair_answer", "remote_set", "remote_unpair"]
  check("phone: the app calls each method", calls.map(m => qml.includes('"' + m + '"')), calls.map(() => true))
  check("phone: a new code starts with both choices off and no account",
    /function remoteStart\(\) \{[^}]*?remoteChosenFor = ""\s+remoteRead = false\s+remoteAsk = false\s+remoteChosen = \[\]/.test(qml), true)
  {
    const { canApprove, approveWhy } = Logic
    const s = settling => ({ request: { id: "r1", kind: "transfer" }, busy: false, chosen: ["Public/A"], risky: false, understood: false, settling })
    check("sheet: Approve waits while another request has just taken its place", [canApprove(s(true)), canApprove(s(false)), approveWhy(s(false))], [false, true, ""])
    check("sheet: that wait is by request id, restarts for another, ends by itself, and stops the click too",
      [/readonly property bool appSettling: appRequestId !== "" && appRequestId !== appSettledFor/.test(qml),
       /onAppRequestIdChanged: \{\s+appSettledFor = ""\s+appSettleTimer\.restart\(\)/.test(qml),
       /id: appSettleTimer\s+interval: root\.appSettleMs\s+onTriggered: root\.appSettledFor = root\.appRequestId/.test(qml),
       /property int appSettleMs: 1000/.test(qml), /settling: appSettling/.test(qml), /\(approve && appSettling\)/.test(qml)],
      [true, true, true, true, true, true])
  }
  check("phone: leaving Settings ends the code", /if \(section !== "settings"\)\s+remoteLeft\(\)/.test(qml), true)
}

// Nearby phones (docs/MESH-SHARE-V1.md).
{
  const L = await import("./qml/logic.mjs");
  const { readFileSync } = await import("node:fs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const on = (mode, chain, messages, more) => ({ mode, chain, messages: messages || { state: "running", runs: mode, port: 30710 }, phones: 0, network: true, qr: true, ...more })
  check("nearby: Off is first", L.MESH_CHOICES.map(c => c.mode), ["off", "share", "local"])
  check("nearby: the screen says what the spec asks",
    [/several GB.*keeps growing/.test(L.MESH_DISK_LINE), /same Wi-Fi/.test(L.MESH_WIFI_LINE) && /not only phones you paired/.test(L.MESH_WIFI_LINE) && /only on your own Wi-Fi/.test(L.MESH_WIFI_LINE),
     /not the rest of this computer/.test(L.meshModeWords("local")), /only the blocks this computer already has/.test(L.meshModeWords("local")), /LEZ still need the internet/.test(L.meshModeWords("local"))],
    [true, true, true, true, true])
  const states = ["off", "starting", "running", "stopping", "stopped", "failed", "needs_stop", "unreadable", "reading", "no_module"]
  check("nearby: \"local only\" is said as running only when it is",
    states.flatMap(state => ["online", null].map(runs => L.meshChainLine(on("local", { state, runs })).text)).some(t => /running, local only/.test(t)), false)
  check("nearby: the hour before phones get blocks is said, and only then",
    [false, true, undefined].map(serving => /about an hour after it starts/.test(L.meshChainLine(on("local", { state: "running", runs: "local", serving })).text)), [true, false, false])
  check("nearby: every state but off has words", states.map(state => L.meshChainLine(on("share", { state })).text !== ""), states.map(s => s !== "off"))
  check("nearby: stopping somebody's node says what stops, and is a button",
    [L.meshChainLine(on("local", { state: "needs_stop", runs: "online" })).action, /Mining stops/.test(L.meshChainLine(on("local", { state: "needs_stop", runs: "online" })).text)], ["stop_node", true])
  check("nearby: messages in another mode say to reopen Basecamp, and what runs now",
    [["local", "off"], ["local", "share"], ["share", "local"], ["share", "other"]].map(([mode, runs]) => { const t = L.meshMessagesLine(on(mode, {}, { state: "reopen", runs })).text; return [/online as usual|local only\. Quit|another app/.exec(t)[0], /Quit Basecamp and open it again/.test(t)] }),
    [["online as usual", true], ["online as usual", true], ["local only. Quit", true], ["another app", true]])
  check("nearby: phones counted, or not claimed",
    [0, 1, 3, null].map(phones => L.meshPhonesLine(on("share", { state: "running" }, null, { phones }))),
    ["No device on your Wi-Fi is connected now.", "1 device on your Wi-Fi is connected now.", "3 devices on your Wi-Fi are connected now.", "Names can't tell yet how many devices are connected."])
  check("nearby: looks again soon only while something changes",
    [null, on("off", { state: "off" }, { state: "off" }), on("share", { state: "running" }), on("share", { state: "starting" }), on("share", { state: "running" }, { state: "starting" })].map(L.meshMoving), [false, false, false, true, true])
  check("nearby: the app calls each method, and only with strings",
    [qml.includes('"mesh_status", []'), qml.includes('"mesh_qr", []'), qml.includes('"mesh_set", [mode, confirm]'), /meshSet\(modelData\.mode, ""\)/.test(qml)], [true, true, true, true])
  const wifi = (name, on2) => L.meshWifiLine(on("local", { state: "running" }, null, { wifi: { name, on: on2 } }))
  check("nearby: this computer's own Wi-Fi is said to be in the code only while it is on",
    [wifi("", true).text, wifi("Nearby", true).kind, wifi("Nearby", false).kind, /isn't in the code/.test(wifi("Nearby", false).text), L.meshWifiLine(null).text], ["", "done", "caution", true, ""])
  check("nearby: the Wi-Fi password is typed as dots, leaves its field, and is never shown",
    [/id: meshWifiPass;[^\n]*secret: true/.test(qml), /var pass = meshWifiPass\.text; meshWifiPass\.text = ""/.test(qml), qml.includes('"mesh_wifi", [name, pass]')], [true, true, true])
  check("nearby: nothing about this computer's own Wi-Fi shows while that is on hold",
    [qml.includes("readonly property bool meshOwnWifi: false"), (qml.match(/visible: root\.meshOwnWifi && root\.meshMode/g) || []).length], [true, 3])
  check("nearby: the disk is agreed to only by its own button", (qml.match(/meshSet\([^)]*"disk"\)/g) || []).length, 1)
}

console.log(failures === 0 ? "ALL PASS" : failures + " FAILED");
// 0.21.20 (deal-room spike S6): a Send that was sent and not seen in a block yet is a wait, never
// "didn't go through"; an older tool's words count too; a revert is still a failure.
{
  const Logic = await import("./qml/logic.mjs");
  const late = { state: "failed", log_tail: "Transaction hash is ab\nError: not seen yet, still checking: the transaction was sent" }
  const old = { state: "failed", log_tail: "submitted ab\nError: the transfer was not applied\n\nCaused by:\n    ab was not applied: it was not in a block after 120 s." }
  const reverted = { state: "failed", problem: "ab was included in block 9 but reverted: its fee of 300000 was charged" }
  check("0.21.20: sent and not seen yet is a wait, a revert is a failure",
    [Logic.jobNotSeenYet(late), Logic.jobNotSeenYet(old), Logic.jobNotSeenYet(reverted), Logic.jobProblem(late, "It didn't go through"), /didn't go through/.test(Logic.jobProblem(late, "It didn't go through")), /reverted/.test(Logic.jobProblem(reverted, "It didn't go through"))],
    [true, true, false, Logic.NOT_SEEN_YET_LINE, false, true])
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8")
  check("0.21.20: the Send's line waits on a change not seen yet",
    [qml.includes('Logic.jobNotSeenYet(value) ? "waiting" : true')], [true])
  // Jef's screen, 17:53-17:56: "one block (about 60 seconds)" for minutes on a slow testnet.
  const who = "Your payment to 4gqTipjN…dFxwND"
  const at = s => Logic.publicSendLine(who, s, "0.4")
  check("0.21.20: a public send's line follows the time",
    [at(0), at(20), at(75), at(180), at(599), at(700)],
    [who + ": sending it publicly, one block (about 60 seconds).",
     who + ": sending it publicly, one block (about 60 seconds), 20s so far.",
     who + ": sending it publicly; its block is taking longer than the usual 60 seconds, 75s so far. It's sent; don't send it again.",
     who + ": taking longer than usual: the network is slow. It's sent; don't send it again. 3 min so far.",
     who + ": taking longer than usual: the network is slow. It's sent; don't send it again. 9 min so far.",
     who + ": not in a block yet, still checking. It's sent; don't send it again. 11 min so far."])
  check("0.21.20: never \"about 60 seconds\" once 60 s have passed",
    [60, 61, 90, 119, 120, 300, 1200].some(s => /about 60 seconds/.test(at(s))), false)
  // Jef's screen: current LEZ 0.4.1 rows sat "under" the Earlier network tab, wrapped onto its own line.
  const rows = [
    { kind: "pay_account", chain: "lez", zone: "lez-0.4.1", earlier: false },     // the LEZ testnet in use
    { kind: "arrived", chain: "lez", zone: "lez-0.4.1", while_closed: true },     // the module leaves `earlier` out
    { kind: "pay_account", chain: "lez", zone: "bridge-0.4", earlier: true },     // our old rc3 chain
    { kind: "pay", chain: "lez", earlier: true },                                 // LEZ 0.3 (home, no zone)
    { kind: "send", chain: "logos" },                                             // the Logos Blockchain
    { kind: "bridge", chain: "lez", zone: "lez-0.4.1" },
  ]
  const kinds = f => Logic.activityFiltered(rows, f).map(r => r.zone || r.chain)
  check("0.21.20: Activity shows this network's rows, earlier ones only on their own",
    [kinds(""), kinds("lez"), kinds("logos"), kinds("bridge"), kinds("earlier")],
    [["lez-0.4.1", "lez-0.4.1", "logos", "lez-0.4.1"], ["lez-0.4.1", "lez-0.4.1", "lez-0.4.1"], ["logos"], ["lez-0.4.1"], ["bridge-0.4", "lez"]])
  check("0.21.20: earlier networks are a link under the rows, not a tab above them",
    [Logic.activityEarlierLink(rows, ""), Logic.activityEarlierLink(rows, "earlier"), Logic.activityEarlierLink(rows.slice(0, 2), ""),
     qml.includes('label: "Earlier network (our test network)"'), qml.includes("Logic.activityEarlierLink(root.activityRows, root.activityFilter)")],
    ["Show 2 entries from earlier test networks (our old LEZ 0.4 test chain, LEZ 0.3)", "", "", false, true])
  check("0.21.20: the public send lines all come from publicSendLine",
    [/sending it publicly, one block \(" \+ \(namesNet/.test(qml), /"Sending the change publicly, one block/.test(qml)], [false, false])
}

// 0.24.2: no empty pages, no false alarms (Nenad's first run, 2026-12-16)
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const logicSrc = readFileSync(new URL("./qml/logic.mjs", import.meta.url), "utf8");

  // 1. Register page never empty.
  const PUB = "HbVK1111111111111111111111111111111111111111";
  const noWallet = L.registerEmptyState({ hasWallet: false, publicAccount: "", namesNet: "0.4", faucetOffered: true, faucetAmount: "20000000" });
  const unfundedWithFaucet = L.registerEmptyState({ hasWallet: true, publicAccount: PUB, namesNet: "0.4", faucetOffered: true, faucetAmount: "20000000" });
  const unfundedNoFaucet = L.registerEmptyState({ hasWallet: true, publicAccount: "Public/" + PUB, namesNet: "0.4", faucetOffered: false });
  const noPubAcct = L.registerEmptyState({ hasWallet: true, publicAccount: "", namesNet: "0.4", faucetOffered: true });
  check("0.24.2 #1: registerEmptyState covers no wallet, unfunded + faucet, unfunded without faucet, no public account, locked",
    [
      [noWallet.actionLabel, noWallet.faucetAccount],
      [unfundedWithFaucet.actionLabel, unfundedWithFaucet.faucetAccount, unfundedWithFaucet.faucetLabel],
      [unfundedNoFaucet.actionLabel, unfundedNoFaucet.faucetAccount],
      [noPubAcct.title, noPubAcct.actionLabel],
      L.registerEmptyState({ locked: true, hasWallet: false }),
    ],
    [
      ["Create my wallet", ""],
      ["Open Wallet", "Public/" + PUB, "Get 20,000,000 test LEZ"],
      ["Open Wallet", ""],
      ["No public account yet", "Open Wallet"],
      null,
    ]);
  check("0.24.2 #1: Main.qml renders registerEmptyPanel when wallet is empty",
    [qml.includes("id: registerEmptyPanel"), qml.includes("Logic.registerEmptyState(")], [true, true]);

  // 2. Price with LEZ unit, account balance next to needed, shortfall + shorter term + never dead Register button.
  const quote = { mode: "fee", prices: { "30d": "5000000", "1y": "20000000", "5y": "80000000", permanent: "200000000" }, rerelease_premium: "0" };
  const feeQ = { base_fee_exec: 8, base_fee_stor: 8, next_base_fee_exec_ceiling: 9, next_base_fee_stor_ceiling: 9 };
  const qp1y = L.quotePrice(quote, "1y");
  const qpPrem = L.quotePrice(Object.assign({}, quote, { rerelease_premium: "1000000" }), "1y");
  check("0.24.2 #2: registerPriceLine includes LEZ unit and estimated network fee",
    [
      L.registerPriceLine(qp1y, feeQ, false),
      L.registerPriceLine(qp1y, null, false),
      L.registerPriceLine(qpPrem, feeQ, false),
      L.registerPriceLine({ mode: "deposit", total: "10000000", base: "10000000", premium: "0", label: "1 year" }, feeQ, false),
    ],
    [
      "Price for 1 year: 20,000,000 LEZ, plus a network fee of about 2,349,000 LEZ.",
      "Price for 1 year: 20,000,000 LEZ, plus a network fee.",
      "Price for 1 year: 21,000,000 LEZ (base 20,000,000 LEZ + re-release premium 1,000,000 LEZ), plus a network fee of about 2,349,000 LEZ.",
      "Deposit 10,000,000 LEZ, refunded in full when you release it, plus a network fee of about 2,349,000 LEZ.",
    ]);
  const sfShort = L.registerShortfall("20000000", { deposit: qp1y.total }, {}, feeQ);
  const sfOk = L.registerShortfall("35000000", { deposit: qp1y.total }, {}, feeQ);
  check("0.24.2 #2: registerBalanceLine shows account LEZ next to needed and shortfall",
    [L.registerBalanceLine("20000000", sfShort), L.registerBalanceLine("35000000", sfOk), L.registerBalanceLine(null, sfOk)],
    [
      "Your account has 20,000,000 LEZ — needs about 28,761,104 LEZ (8,761,104 LEZ short).",
      "Your account has 35,000,000 LEZ (needs about 28,761,104 LEZ including fee hold).",
      "",
    ]);
  const shorter30 = L.registerShorterTerm(quote, "1y", "20000000", {}, feeQ);
  const shorterNone = L.registerShorterTerm(quote, "1y", "1000000", {}, feeQ);
  const shorterOn30 = L.registerShorterTerm(quote, "30d", "20000000", {}, feeQ);
  check("0.24.2 #2: registerShorterTerm offers 30 days when 1 year is short and 30 days fits",
    [shorter30 ? [shorter30.term, shorter30.label, shorter30.total] : null, shorterNone, shorterOn30],
    [["30d", "30 days", "5000000"], null, null]);
  check("0.24.2 #2: registerDisabledReason explains every otherwise-silent disabled state",
    [
      L.registerDisabledReason({ alreadyMine: true }),
      L.registerDisabledReason({ quoteLoading: true }),
      L.registerDisabledReason({ deposit: null }),
      L.registerDisabledReason({ deposit: { mode: "unconfigured" } }),
      L.registerDisabledReason({ deposit: { tier: "locked" } }),
      L.registerDisabledReason({ deposit: { mode: "fee" }, shortfallEnough: false }),
      L.registerDisabledReason({ deposit: { mode: "fee" }, shortfallEnough: true }),
    ],
    [
      "You already hold this name.",
      "Checking the price…",
      "Checking the registry price…",
      "This registry isn't open for registrations yet.",
      "This name is locked. Please ask Jef to release it.",
      "",
      "",
    ]);
  check("0.24.2 #2: Main.qml wires registerPriceLine, registerBalanceLine, registerShorterTerm, registerDisabledReason",
    [qml.includes("Logic.registerPriceLine("), qml.includes("Logic.registerBalanceLine("), qml.includes("Logic.registerShorterTerm("), qml.includes("Logic.registerDisabledReason(")],
    [true, true, true, true]);

  // 3 & 6. Faucet slow answer is amber waiting + polls balance + reports "Arrived: +X LEZ." + clears stale errors.
  const nenadErr = "Can't reach the bridge test network: https://lez.nameswallet.app/official: Dns Failed? no, timed out reading response";
  const realTimedOut = "Can't reach the bridge test network: https://lez.nameswallet.app/official: io: timed out reading response";
  const connRefused = "Can't reach the bridge test network: https://lez.nameswallet.app/official: Connection Failed: connection refused";
  const dnsErr = "Can't reach the bridge test network: https://lez.nameswallet.app/official: Dns Failed: failed to lookup address";
  const refusedErr = "the bridge test network refused bridge_faucet: already funded today";
  check("0.24.2 #3: faucetClaimError treats post-send read timeout as amber waiting, real failures as red problem with LEZ testnet wording",
    [
      L.faucetClaimError(realTimedOut),
      L.faucetClaimError("faucet_claim took too long"),
      L.faucetClaimError(connRefused),
      L.faucetClaimError(dnsErr),
      L.faucetClaimError(refusedErr),
    ],
    [
      { timedOutAfterSend: true, line: "Asked the faucet. Test LEZ usually arrives in a minute or two.", kind: "waiting" },
      { timedOutAfterSend: true, line: "Asked the faucet. Test LEZ usually arrives in a minute or two.", kind: "waiting" },
      { timedOutAfterSend: false, line: "Can't reach the LEZ testnet: https://lez.nameswallet.app/official: Connection Failed: connection refused", kind: "problem" },
      { timedOutAfterSend: false, line: "Can't reach the LEZ testnet: https://lez.nameswallet.app/official: Dns Failed: failed to lookup address", kind: "problem" },
      { timedOutAfterSend: false, line: "the LEZ testnet refused bridge_faucet: already funded today", kind: "problem" },
    ]);
  const acctP = "Public/" + PUB;
  const bnEmpty = { read: { accounts: [{ account: acctP, found: false }] } };
  const bnFunded = { read: { accounts: [{ account: acctP, found: true, native: "20000000" }] } };
  const bnMore = { read: { accounts: [{ account: acctP, found: true, native: "40000000" }] } };
  const waitingSt = { [acctP]: { busy: false, line: L.FAUCET_WAITING_LINE, kind: "waiting", before: "0", watchUntil: 1000000 } };
  const recWait = L.reconcileFaucetStates(waitingSt, bnEmpty, [], 500000);
  const recArrived = L.reconcileFaucetStates(waitingSt, bnFunded, [], 560000);
  const recExpired = L.reconcileFaucetStates(waitingSt, bnEmpty, [], 1000001);
  // Item 6: a stale RED faucet error clears and shows Arrived once the balance rises.
  const staleRed = { [acctP]: { busy: false, line: "Some error.", kind: "problem", before: "20000000", watchUntil: 0 } };
  const recCleared = L.reconcileFaucetStates(staleRed, bnMore, [], 560000);
  check("0.24.2 #3 & #6: reconcileFaucetStates reports Arrived on balance rise, clears stale red errors, stops polling at window end",
    [
      [recWait.changed, recWait.arrived, L.faucetAnyWatching(recWait.state)],
      [recArrived.changed, recArrived.arrived, recArrived.state[acctP].line, recArrived.state[acctP].kind, L.faucetAnyWatching(recArrived.state)],
      [recExpired.changed, recExpired.arrived, recExpired.state[acctP].kind, L.faucetAnyWatching(recExpired.state)],
      [recCleared.changed, recCleared.arrived, recCleared.state[acctP].line, recCleared.state[acctP].kind],
      L.bridgeNetHasFunded(bnFunded, [acctP]),
      L.bridgeNetHasFunded(bnEmpty, [acctP]),
    ],
    [
      [false, false, true],
      [true, true, "Arrived: +20,000,000 LEZ.", "done", false],
      [true, false, "waiting", false],
      [true, true, "Arrived: +20,000,000 LEZ.", "done"],
      true,
      false,
    ]);
  check("0.24.2 #3 & #6: Main.qml wires faucetClaimError, reconcileFaucet, scheduleFaucetPoll, clears faucetError on funds",
    [qml.includes("Logic.faucetClaimError("), qml.includes("reconcileFaucet("), qml.includes("scheduleFaucetPoll()"), qml.includes("Logic.bridgeNetHasFunded(")],
    [true, true, true, true]);

  // 4. Wording: no user-visible "bridge test network" in Main.qml or logic.mjs (comments allowed).
  const nonCommentBridgeQml = qml.split("\n").filter(l => !/^\s*\/\//.test(l) && /bridge test network/i.test(l));
  const nonCommentBridgeLogic = logicSrc.split("\n").filter(l => !/^\s*\/\//.test(l) && /bridge test network/i.test(l) && !/plainNetworkWords|bridge test network\|LEZ testnet/.test(l) && !/replace\(\/\\b/.test(l));
  check("0.24.2 #4: plainNetworkWords and zero user-visible 'bridge test network' strings in Main.qml / logic.mjs",
    [
      L.plainNetworkWords("Can't reach the bridge test network: timed out"),
      L.plainNetworkWords("Bridge test network"),
      L.plainNetworkWords("The bridge test network can't be reached."),
      nonCommentBridgeQml.length,
      nonCommentBridgeLogic.length,
      qml.includes("Logic.plainNetworkWords("),
    ],
    [
      "Can't reach the LEZ testnet: timed out",
      "LEZ testnet",
      "The LEZ testnet can't be reached.",
      0,
      0,
      true,
    ]);

  // 5. Token set-up result shows one line (never "done" and "waiting" at once).
  check("0.24.2 #5: isTokenSetupWaitNotice and activeAppRequestUpdate for own_call / own_wrap",
    [
      L.isTokenSetupWaitNotice("Sent; waiting for its block (about 60 seconds)…"),
      L.isTokenSetupWaitNotice("Sending 2,400 LEZ to your new account for Names. One block, about 60 seconds; then it is set up."),
      L.isTokenSetupWaitNotice("Taken off your list."),
      L.activeAppRequestUpdate({ state: "done" }, { kind: "own_call", account: "Public/HbVK…1111", token_name: "Names" }),
      L.activeAppRequestUpdate({ state: "done" }, { kind: "own_wrap", title: "Wrap LEZ" }),
      qml.includes("Logic.isTokenSetupWaitNotice(root.notice)"),
      qml.includes('kind: "own_call"'),
    ],
    [
      true,
      true,
      false,
      { done: true, refresh: true, notice: "Set up. Public/HbVK…1111 can now receive Names; it's on your list.", tone: false },
      { done: true, refresh: true, notice: "Wrap LEZ: done.", tone: false },
      true,
      true,
    ]);

  // 7. Proving tool as a normal (non-red) setup step, matching built-in prover_tool.json.
  const proverJson = JSON.parse(readFileSync(new URL("../basecamp-module/rust-lib/src/prover_tool.json", import.meta.url), "utf8")).platforms["macos-arm64"];
  check("0.24.2 #7: PROVER_TOOL matches basecamp-module/rust-lib/src/prover_tool.json and proverSetupNeeded works",
    [
      L.PROVER_TOOL.url === proverJson.url,
      L.PROVER_TOOL.sha256 === proverJson.sha256,
      L.PROVER_TOOL.approx_mb === proverJson.approx_mb,
      L.PROVER_TOOL.verify_line,
      L.proverSetupNeeded("0.4", true, { bare: true, prove: false, token_report: true }, "/bin/names"),
      L.proverSetupNeeded("0.4", true, { bare: false, prove: true, token_report: false }, "/bin/names"),
      L.proverSetupNeeded("0.4", true, { bare: false, prove: true, token_report: true }, "/bin/names"),
      L.proverSetupNeeded("0.3", true, { bare: true, prove: false }, "/bin/names"),
      L.proverSetupNeeded("0.4", false, { bare: true, prove: false }, "/bin/names"),
    ],
    [
      true,
      true,
      true,
      "Checked against the fingerprint built into this app before it is used.",
      true,
      true,
      false,
      false,
      false,
    ]);
  check("0.24.2 #7: Main.qml offers proving tool up front on Wallet and not as red error on call sheet",
    [
      qml.includes("component ProverTrustNote:"),
      qml.includes("id: walletProverCard"),
      qml.includes("!Logic.tokenTrialNeedsProver(sheetBody.request, root.appChosen)"),
      (qml.match(/ProverTrustNote \{\}/g) || []).length,
    ],
    [true, true, true, 3]);

  // 8. Token address on Wallet row in short form (first 6 … last 4) with full on hover/click next to Copy.
  const DEF = "A8gixPChaXwPbMSoC1Pt54pP53Kk3KiXcJacfELubVzm";
  check("0.24.2 #8: tokenAddressShort formats first 6 … last 4 and Main.qml wires TokenAddressRow",
    [
      L.tokenAddressShort(DEF),
      L.tokenAddressShort("SHORT123"),
      L.tokenAddressShort(""),
      qml.includes("component TokenAddressRow:"),
      (qml.match(/TokenAddressRow \{/g) || []).length,
    ],
    ["A8gixP…bVzm", "SHORT123", "", true, 2]);
}

// 0.24.2 part 2: old answers on resolve/recipient, false "wasn't sent", proving tool card on Linux (2026-12-16)
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");

  // 1. Send to a name: fresh-only resolve/recipient, separate unregistered vs no-public-account,
  //    and "Checking <name>…" button while reading.
  const unreg = L.sendNameResolved("nenad", null, { publicLez: false, ownAccounts: [] });
  const unregUndef = L.sendNameResolved("nenad", undefined, { publicLez: true, ownAccounts: [] });
  const privOnly = L.sendNameResolved("privonly", { name: "privonly", account: "" }, { publicLez: false, ownAccounts: [] });
  const okPub = L.sendNameResolved("nenad", { name: "nenad", account: "Public/7tMz", seen: true }, { publicLez: false, ownAccounts: [] });
  check("0.24.2 part 2 #1: sendNameResolved separates unregistered vs no public account",
    [
      unreg,
      unregUndef,
      privOnly,
      okPub,
      L.sendNameAccountLine(unreg),
      L.tokenToNameLine(unreg, "NAMES"),
      L.sendNameAccountLine(privOnly),
      L.tokenToNameLine(privOnly, "NAMES"),
      L.sendNameAccountLine({ name: "nenad", account: "", state: "reading" }),
    ],
    [
      { name: "nenad", account: "", state: "none", registered: false },
      { name: "nenad", account: "", state: "none", registered: false },
      { name: "privonly", account: "", state: "none", registered: true },
      { name: "nenad", account: "7tMz", state: "ok" },
      "nenad isn't a registered name.",
      "nenad isn't a registered name.",
      "None: privonly takes no public payments, so this can't be sent.",
      "None: privonly takes no public payments, so this can't be sent.",
      "Reading nenad…",
    ]);
  check("0.24.2 part 2 #1: sendConfirmLabel shows Checking <name>… while reading and replyIsUpdating/Stale work",
    [
      L.sendConfirmLabel("", "token", { name: "nenad", account: "", state: "reading" }),
      L.sendConfirmLabel("", "lez", { name: "nenad", account: "", state: "reading" }),
      L.sendConfirmLabel("Sending…", "token", { name: "nenad", account: "", state: "reading" }),
      L.sendConfirmLabel("", "token", { name: "nenad", account: "7tMz", state: "ok" }),
      L.sendConfirmLabel("", "chain", { name: "nenad", account: "", state: "reading" }),
      L.replyIsUpdating({ updating: true }),
      L.replyIsUpdating({ updating: false }),
      L.replyIsUpdating(null),
      L.replyIsStale({ stale: true }),
      L.replyIsStale({ stale: false }),
    ],
    ["Checking nenad…", "Checking nenad…", "Sending…", "Send it", "Send it", true, false, false, true, false]);
  check("0.24.2 part 2 #1: Main.qml waits for fresh resolve/recipient answers and labels Send button",
    [
      qml.includes('askLater("resolve", [name], function(found, reply)'),
      qml.includes("Logic.sendConfirmLabel(root.sendingLine(), root.sendKind, root.sendNameAccount)"),
      qml.includes('askWithReply("recipient", [bare !== "" ? bare : to])'),
      qml.includes('askLater("recipient", [name], function(found, reply)'),
      qml.includes('askLater("resolve", [name], function(record, reply)'),
      qml.includes('askLater("resolve", [asked], function(record, reply)'),
      qml.includes('askWithReply("resolve", [name])'),
    ],
    [true, true, true, true, true, true, true]);

  // 2. Register: never false "wasn't sent" while queued/running or job state unknown.
  const cf = { name: "nenad", at: 1000 };
  check("0.24.2 part 2 #2: commitFollowState never says not-sent while job is queued/running or unknown",
    [
      // Unknown job state (register_with_term): stays waiting past 50s, lost only at 12 min
      L.commitFollowState(cf, [], [], 1000 + 60000),
      L.commitFollowState(cf, [], [], 1000 + 5 * 60000, 0, null),
      L.commitFollowState(cf, [], [], 1000 + L.COMMIT_FOLLOW_MS, 0, null),
      // Queued or running job: stays waiting even past 50s and 12 min
      L.commitFollowState(cf, [], [], 1000 + 60000, 0, { state: "queued" }),
      L.commitFollowState(cf, [], [], 1000 + 60000, 0, { state: "running", note: "Waiting for another change…" }),
      L.commitFollowState(cf, [], [], 1000 + L.COMMIT_FOLLOW_MS + 1000, 0, { state: "running" }),
      // Ended job (done or failed) without commitment: waiting before 50s, not-sent after 50s
      L.commitFollowState(cf, [], [], 1000 + 20000, 0, { state: "failed" }),
      L.commitFollowState(cf, [], [], 1000 + 60000, 0, { state: "failed" }),
      L.commitFollowState(cf, [], [], 1000 + 60000, 0, { state: "done" }),
      // Ended job with commitment found in pendingNames: found
      L.commitFollowState(cf, [{ name: "nenad" }], [], 1000 + 60000, 0, { state: "done" }),
    ],
    ["waiting", "waiting", "lost", "waiting", "waiting", "waiting", "waiting", "not-sent", "not-sent", "found"]);
  const runningNoteLine = L.commitFollowLine(cf, "waiting", { state: "running", note: "Waiting for the batch to pause (up to a minute)…" });
  const queuedNoteLine = L.commitFollowLine(cf, "waiting", { state: "queued", note: "Waiting behind another change" });
  const lostLine = L.commitFollowLine(cf, "lost");
  check("0.24.2 part 2 #2: commitFollowLine shows job note while waiting, safe lost wording, and commitFollowJob maps boardJob",
    [
      runningNoteLine.includes("Waiting for the batch to pause (up to a minute)…"),
      runningNoteLine.includes("continues by itself"),
      queuedNoteLine.includes("Waiting behind another change."),
      lostLine.includes("Look in Activity before registering again."),
      lostLine.includes("Press Register again"),
      L.commitFollowJob(cf, { kind: "register", name: "nenad", note: "Waiting…" }),
      L.commitFollowJob(cf, { kind: "pay", name: "nenad" }),
      L.commitFollowJob(cf, { kind: "register", name: "other" }),
      L.commitFollowJob(cf, null),
      qml.includes("Logic.commitFollowJob("),
    ],
    [
      true,
      true,
      true,
      true,
      false,
      { state: "running", note: "Waiting…" },
      null,
      null,
      null,
      true,
    ]);

  // 3. Proving tool card on Linux: never shows macOS URL/SHA-256 on Linux or other non-osx OSes.
  const allProverJson = JSON.parse(readFileSync(new URL("../basecamp-module/rust-lib/src/prover_tool.json", import.meta.url), "utf8")).platforms;
  const osxInfo = L.proverToolForPlatform("osx");
  const linuxInfo = L.proverToolForPlatform("linux");
  const winInfo = L.proverToolForPlatform("windows");
  const linuxReal = L.proverToolForPlatform("linux", {
    linux: { url: "https://github.com/jefdiesel/logos-names/releases/download/names-0.21.0/names-lez04-prove-linux-x86_64", sha256: "a".repeat(64), approx_mb: 82 }
  });
  check("0.24.2 part 2 #3: proverToolForPlatform hides macOS URL/SHA-256 on Linux and supports real per-OS entries",
    [
      osxInfo.hasSource,
      osxInfo.url === allProverJson["macos-arm64"].url,
      osxInfo.sha256 === allProverJson["macos-arm64"].sha256,
      osxInfo.approx_mb,
      linuxInfo.hasSource,
      linuxInfo.url,
      linuxInfo.sha256,
      linuxInfo.approx_mb,
      winInfo.hasSource,
      L.proverEntryHasSource(allProverJson["linux-x86_64"]),
      linuxReal.hasSource,
      linuxReal.approx_mb,
      L.proverSetupLead("osx").includes("about 52 MB"),
      L.proverSetupLead("linux").includes("about 54 MB"),
      qml.includes("Logic.proverToolForPlatform(Qt.platform.os)"),
      qml.includes("visible: root.proverToolInfo.hasSource"),
      qml.includes("Logic.PROVER_TOOL.url"),
      qml.includes("Logic.PROVER_TOOL.sha256"),
    ],
    [
      true,
      true,
      true,
      52,
      true,
      allProverJson["linux-x86_64"].url,
      allProverJson["linux-x86_64"].sha256,
      54,
      false,
      true,
      true,
      82,
      true,
      true,
      true,
      true,
      false,
      false,
    ]);
}

// Names 0.24.4: one shared prover. The card downloads RISC Zero's own archive (pinned per OS in
// prover_tool.json and mirrored here), and with no LEZ 0.4 tool yet the bundled one goes in first.
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const doc = JSON.parse(readFileSync(new URL("../basecamp-module/rust-lib/src/prover_tool.json", import.meta.url), "utf8"));
  check("0.24.4: RISC Zero's archives for both OSes, mirrored, and the install routes to the bundled tool", [
    doc.r0vm_version,
    L.PROVER_TOOL.r0vm_version,
    L.PROVER_TOOL_PLATFORMS.osx.url === doc.platforms["macos-arm64"].url && L.PROVER_TOOL_PLATFORMS.osx.sha256 === doc.platforms["macos-arm64"].sha256,
    L.PROVER_TOOL_PLATFORMS.linux.url === doc.platforms["linux-x86_64"].url && L.PROVER_TOOL_PLATFORMS.linux.sha256 === doc.platforms["linux-x86_64"].sha256,
    L.PROVER_TOOL_PLATFORMS.linux.approx_mb === doc.platforms["linux-x86_64"].approx_mb,
    /^https:\/\/github\.com\/risc0\/risc0\/releases\/download\/v3\.1\.0\//.test(doc.platforms["macos-arm64"].url),
    qml.includes('if (namesNet === "0.4" && cliPath === "") {\n            installBundledTool(false)'),
    qml.includes("About 80 MB"),
    qml.includes("(about 80 MB)"),
  ], ["3.1.0", "3.1.0", true, true, true, true, true, false, false]);
}

// Registration messaging pass (names-rlnreg): checkbox ticked by default, asking/confirming/ready
// wording shared with Messages, unticked keeps 0.21.18 privacy, and no-main-name uses setMain.
{
  const L = await import("./qml/logic.mjs");
  const P = "ab".repeat(32);

  // msgRlnLine: asking, confirming (amber), ready (with and without rate), needs_funds, refused.
  const askingCheck = L.msgRlnLine({ state: "online", rln: { state: "checking", phase: "asking", text: "Messaging pass: asking…" } });
  const askingProg = L.msgRlnLine({ state: "online", rln: { state: "in_progress", phase: "asking", text: "Messaging pass: asking…" } });
  const confirming = L.msgRlnLine({ state: "online", rln: { state: "in_progress", phase: "confirming", text: "Messaging pass: confirming…" } });
  const confirmingFallback = L.msgRlnLine({ state: "online", rln: { state: "in_progress", phase: "confirming" } });
  const readyRated = L.msgRlnLine({ state: "online", rln: { state: "active", phase: "ready", rate_limit: 100, text: "Messaging pass: ready (100 messages per 10 minutes)" } });
  const readyBare = L.msgRlnLine({ state: "online", rln: { state: "active", phase: "ready", rate_limit: 0, text: "Messaging pass: ready" } });
  const needsFunds = L.msgRlnLine({ state: "online", rln: { state: "needs_funds", retry: true, text: "No free messaging pass (z).", payer: P, required: "182000000", balance: "5" } });
  const refusedRetry = L.msgRlnLine({ state: "online", rln: { state: "refused", retry: true, text: "No messaging pass yet: x." } });
  const refusedNoRetry = L.msgRlnLine({ state: "online", rln: { state: "refused", retry: false, text: "Update Basecamp." } });

  check("msgRlnLine: asking, confirming (amber), ready, needs_funds and refused words and kinds",
    [
      [askingCheck.phase, askingCheck.kind, askingCheck.text, askingCheck.retry],
      [askingProg.phase, askingProg.kind, askingProg.text, askingProg.retry],
      [confirming.state, confirming.phase, confirming.kind, confirming.text, confirming.retry],
      [confirmingFallback.state, confirmingFallback.kind, confirmingFallback.text],
      [readyRated.phase, readyRated.kind, readyRated.text, readyRated.retry],
      [readyBare.phase, readyBare.kind, readyBare.text],
      [needsFunds.phase, needsFunds.kind, needsFunds.retry],
      [refusedRetry.phase, refusedRetry.kind, refusedRetry.retry],
      [refusedNoRetry.phase, refusedNoRetry.kind, refusedNoRetry.retry],
    ],
    [
      ["asking", "working", "Messaging pass: asking…", false],
      ["asking", "working", "Messaging pass: asking…", false],
      ["confirming", "confirming", "waiting", "Messaging pass: confirming…", false],
      ["confirming", "waiting", "Messaging pass: confirming…"],
      ["ready", "done", "Messaging pass: ready (100 messages per 10 minutes)", false],
      ["ready", "done", "Messaging pass: ready"],
      ["needs_funds", "waiting", true],
      ["refused", "problem", true],
      ["refused", "problem", false],
    ]);

  // registerMsgPlan: unticked does nothing; ticked turns on and sets main only when none exists.
  check("registerMsgPlan: unticked vs ticked with/without main name",
    [
      L.registerMsgPlan(false, ""),
      L.registerMsgPlan(false, "alice"),
      L.registerMsgPlan(undefined, ""),
      L.registerMsgPlan(true, "alice"),
      L.registerMsgPlan(true, ""),
      L.registerMsgPlan(true, "   "),
    ],
    [
      { turnOn: false, setMain: false },
      { turnOn: false, setMain: false },
      { turnOn: false, setMain: false },
      { turnOn: true, setMain: false },
      { turnOn: true, setMain: true },
      { turnOn: true, setMain: true },
    ]);

  // registerMsgLabel: discloses main-name side effect and network fee when wallet has no main name.
  check("registerMsgLabel: quotes main-name cost when no main name, unchanged when wallet has one",
    [
      L.registerMsgLabel("satoshi", false, { base_fee_exec: "8" }),
      L.registerMsgLabel("satoshi", false, null),
      L.registerMsgLabel("", false, null),
      L.registerMsgLabel("satoshi", true, { base_fee_exec: "8" }),
      L.registerMsgLabel("satoshi", true, null),
      L.registerMsgLabel("satoshi", "alice", { base_fee_exec: "8" }),
      L.registerMsgLabel("satoshi", "   ", { base_fee_exec: 8 }),
    ],
    [
      "Turn on messages (gets this computer a messaging pass; also makes satoshi your main name, may cost about 416,000 LEZ)",
      "Turn on messages (gets this computer a messaging pass; also makes satoshi your main name, may cost a network fee)",
      "Turn on messages (gets this computer a messaging pass; also makes this name your main name, may cost a network fee)",
      "Turn on messages (gets this computer a messaging pass)",
      "Turn on messages (gets this computer a messaging pass)",
      "Turn on messages (gets this computer a messaging pass)",
      "Turn on messages (gets this computer a messaging pass; also makes satoshi your main name, may cost about 416,000 LEZ)",
    ]);

  // registerPassLine: unticked hides pass in every state; ticked agrees with msgRlnLine and starts with asking.
  const stAsking = { state: "online", rln: { state: "in_progress", phase: "asking", text: "Messaging pass: asking…" } };
  const stConfirming = { state: "online", rln: { state: "in_progress", phase: "confirming", text: "Messaging pass: confirming…" } };
  const stReady = { state: "online", rln: { state: "active", phase: "ready", rate_limit: 100, text: "Messaging pass: ready (100 messages per 10 minutes)" } };
  const stFunds = { state: "online", rln: { state: "needs_funds", retry: true, text: "No free messaging pass (z).", payer: P, required: "182000000", balance: "5" } };
  const stRefused = { state: "online", rln: { state: "refused", retry: true, text: "No messaging pass yet: x." } };

  check("registerPassLine: unticked shows nothing in every RLN state",
    [
      L.registerPassLine(null, false).state,
      L.registerPassLine(stAsking, false).state,
      L.registerPassLine(stConfirming, false).state,
      L.registerPassLine(stReady, false).state,
      L.registerPassLine(stFunds, false).state,
      L.registerPassLine(stRefused, false).state,
    ],
    ["", "", "", "", "", ""]);

  check("registerPassLine: ticked matches msgRlnLine across all states, starts asking before status arrives, hides when RLN off",
    [
      L.registerPassLine(null, true).text,
      L.registerPassLine({ state: "offline", rln: { state: "checking" } }, true).text,
      L.registerPassLine({ state: "online", rln: { state: "off" } }, true).state,
      L.registerPassLine({ state: "offline", presence: "down", rln: { state: "checking" } }, true).kind,
      L.registerPassLine(stAsking, true),
      L.registerPassLine(stConfirming, true),
      L.registerPassLine(stReady, true),
      L.registerPassLine(stFunds, true),
      L.registerPassLine(stRefused, true),
    ],
    [
      "Messaging pass: asking…",
      "Messaging pass: asking…",
      "",
      "problem",
      L.msgRlnLine(stAsking),
      L.msgRlnLine(stConfirming),
      L.msgRlnLine(stReady),
      L.msgRlnLine(stFunds),
      L.msgRlnLine(stRefused),
    ]);

  // registerResultNoticeName & registerPassPollingNeeded.
  const resMap = {
    satoshi: { text: "satoshi is yours.", kind: "done", passWanted: true },
    quiet: { text: "quiet is yours.", kind: "done", passWanted: false },
    bad: { text: "bad: failed", kind: "problem", passWanted: false },
  };
  check("registerResultNoticeName: matches only finished registrations with passWanted",
    [
      L.registerResultNoticeName("satoshi is yours.", resMap),
      L.registerResultNoticeName("quiet is yours.", resMap),
      L.registerResultNoticeName("bad: failed", resMap),
      L.registerResultNoticeName("Something else.", resMap),
    ],
    ["satoshi", "", "", ""]);

  check("registerPassPollingNeeded: polls while checking/asking/in_progress/confirming, stops on needs_funds, refused, active, off or none wanted",
    [
      L.registerPassPollingNeeded(resMap, null),
      L.registerPassPollingNeeded(resMap, { state: "online", rln: { state: "checking" } }),
      L.registerPassPollingNeeded(resMap, { state: "online", rln: { state: "asking" } }),
      L.registerPassPollingNeeded(resMap, stAsking),
      L.registerPassPollingNeeded(resMap, stConfirming),
      L.registerPassPollingNeeded(resMap, { state: "online", rln: { state: "confirming" } }),
      L.registerPassPollingNeeded(resMap, stFunds),
      L.registerPassPollingNeeded(resMap, stRefused),
      L.registerPassPollingNeeded(resMap, stReady),
      L.registerPassPollingNeeded(resMap, { state: "online", rln: { state: "off" } }),
      L.registerPassPollingNeeded({ quiet: resMap.quiet }, stAsking),
    ],
    [true, true, true, true, true, true, false, false, false, false, false]);

  // Wiring checks in Main.qml and rln.rs.
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const rlnRs = readFileSync(new URL("../basecamp-module/rust-lib/src/rln.rs", import.meta.url), "utf8");
  const msgLabelCalls = (qml.match(/Logic\.registerMsgLabel\(root\.missing,\s*root\.registerCurrentMain !== "",\s*root\.feeQuote\)/g) || []).length;
  check("register messaging pass wiring: checkbox ticked by default, both checkboxes use registerMsgLabel with registerCurrentMain, reuses msgTurnOn and setMain, rln.rs reports confirming phase",
    [
      qml.includes("property bool turnOnMessagesOnRegister: true"),
      msgLabelCalls === 2,
      qml.includes("Logic.registerMsgPlan(wantMsg, registerCurrentMain)"),
      qml.includes("Logic.registerPassLine("),
      qml.includes("msgTurnOn(name, {"),
      qml.includes("setMain(name)"),
      rlnRs.includes('"phase": "confirming"'),
      rlnRs.includes('"Messaging pass: confirming…"'),
      !/\b0n\b/.test(qml),
    ],
    [true, true, true, true, true, true, true, true, true]);
}

// Step 2 is sent only while the last block is under 40 s old: on a slow network an ask every 30 s
// missed it for 16 minutes (2026-12-23). A busy answer is followed by a sooner ask.
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const driver = qml.slice(qml.indexOf("function revealDue()"), qml.indexOf("property real revealAskedAt"));
  check("step 2: after a busy answer it is asked again within 10 s, by the same timer",
    [/revealBusy = message === moduleBusy/.test(driver), /revealing = false\s+revealBusy = false/.test(driver),
     /id: revealTimer\s+interval: root\.revealBusy \? 6000 : 30000/.test(qml)], [true, true, true]);
}

// A payment approved from the phone lands on Activity: "Sending…" stayed there until Refresh, since
// the page was read again only while the Wallet page was open (2026-12-23).
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Activity reads itself again while something is on its way, like the Wallet page",
    /running: \(root\.section === "wallet" \|\| root\.section === "activity"\) && root\.activityMoving\s+onTriggered: \{ root\.loadActivity\(\)/.test(qml), true);
}

// A phone asked to pay an account new on LEZ: the sheet said "paste that instead", with nowhere to paste (2026-12-23).
{
  const L = await import("./qml/logic.mjs");
  const phone = L.approvalRefusedWords(L.UNSEEN_ACCOUNT_MSG, "phone:0123456789abcdef"), app = L.approvalRefusedWords("x " + L.UNSEEN_ACCOUNT_MSG, "some_app");
  check("approval sheet: a new account's first payment says what to do, for a phone and for an app",
    [/^Nothing was sent:/.test(phone), /from your phone with that key/.test(phone), /Wallet > Send/.test(app), /paste/.test(phone + app), L.approvalRefusedWords("other", "phone:0123456789abcdef")],
    [true, true, true, false, "other"]);
  check("approval sheet: Main.qml uses those words", readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8").includes("sentence(Logic.approvalRefusedWords(f.message, f.request.app))"), true);
}

// Searching a reserved name said "Available" for 9 to 20 seconds, until its tier was read (2026-12-24).
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const locked = { tier: "locked" }, normal = { tier: "normal" };
  const state = (o) => L.missingState ? L.missingState(o) : "none";
  check("search: a name is free only once its tier is read",
    [state({ name: "satoshi", deposit: null }), state({ name: "satoshi", deposit: null, failed: true }), state({ name: "satoshi", deposit: normal }), state({ name: "rose", deposit: locked }), state({ name: "satoshi", deposit: null, underway: true })],
    ["checking", "failed", "free", "reserved", "underway"]);
  check("search: a short name is reserved at once by the registry's own length, never by a fixed one; its own answer wins",
    [state({ name: "lily", deposit: null, lockedUpTo: 4 }), state({ name: "lily", deposit: null, lockedUpTo: 0 }), state({ name: "lily", deposit: null, lockedUpTo: 2 }), state({ name: "a.b", deposit: null, lockedUpTo: 4 }), state({ name: "lily", deposit: normal, lockedUpTo: 4 }), state({ name: "lily", deposit: null, lockedUpTo: 4, failed: true })],
    ["reserved", "checking", "checking", "checking", "free", "reserved"]);
  check("search: the reserved line follows the registry's length", L.reservedLine ? [L.reservedLine(4), L.reservedLine(2), L.reservedLine(0)] : [],
    ["Reserved: common names and names of one to four characters are locked. Please ask Jef to release this name.", "Reserved: common names and names of one to two characters are locked. Please ask Jef to release this name.", "Reserved: common names and some short names are locked. Please ask Jef to release this name."]);

  // Main.qml's own functions, run against a stand-in for the module.
  const body = (name) => { const from = qml.indexOf(`    function ${name}(`); return qml.slice(from, qml.indexOf("\n    }\n", from) + 7); };
  const world = (more) => {
    const w = Object.assign({ missing: "", deposit: null, depositFailed: false, depositAsk: 0, depositPatience: 60000, registerTerm: "1y", record: null, page: null, tool: "", notice: "", noticeKind: "", feeQuote: {}, moduleBusy: "busy",
      asks: [], later: [], now: 0, console: { log() {} }, Logic: L, said: [],
      loadQuote() {}, loadCliBalance() {}, sentence: (x) => x, say(t) { w.said.push(t) }, sayRead(t) { w.said.push(t) },
      normalized: (n) => n, waitAgain: (m) => m === "busy", askLater(method, args, done, failed) { w.asks.push({ name: args[0], done, failed }) },
      againAfter(ms, fn) { w.later.push(fn) }, againWhenFree(key, fn) { w.later.push(fn) } }, more);
    w.Date = { now: () => w.now };
    w.loadDeposit = new Function("w", `with (w) { return (${body("loadDeposit").trim()}) }`)(w);
    w.read = new Function("w", `with (w) { return (${body("read").trim()}) }`)(w);
    w.state = () => state({ name: w.missing, deposit: w.deposit, failed: w.depositFailed, lockedUpTo: 0 });
    return w;
  };
  let w = world({ missing: "alpha" });
  w.loadDeposit("alpha"); w.missing = "lilyx"; w.loadDeposit("lilyx");
  w.asks[0].done(normal);
  const afterOld = w.state();
  w.asks[1].done(locked);
  w.missing = "alpha"; w.loadDeposit("alpha"); w.missing = "lilyx"; w.loadDeposit("lilyx"); w.missing = "alpha"; w.loadDeposit("alpha");
  w.asks[2].failed("no route");
  check("search: an answer for an earlier name, or an earlier check of this one, is dropped", [afterOld, w.state()], ["checking", "checking"]);

  w = world({ missing: "satoshi" });
  w.loadDeposit("satoshi");
  const states = [];
  for (let i = 0; i < 30 && w.state() === "checking"; i++) { w.now += 10000; w.asks[w.asks.length - 1].failed("busy"); states.push(w.state()); if (w.later.length) w.later.shift()(); }
  check("search: a busy module is asked again for a minute, then it is said; never free, never for good", [states.length, new Set(states.slice(0, -1)).size, states[states.length - 1]], [6, 1, "failed"]);
  w.loadDeposit("satoshi");
  const again = w.state();
  w.asks[w.asks.length - 1].done(normal);
  check("search: Check again starts a new check, and its answer shows", [again, w.state()], ["checking", "free"]);
  w = world({ missing: "satoshi" }); w.loadDeposit("satoshi"); w.asks[0].failed("the sequencer didn't answer");
  const refused = w.state();
  w.loadDeposit("satoshi"); w.asks[1].done(null);
  check("search: a failed read, or an empty answer, is said at once", [refused, w.state()], ["failed", "failed"]);

  w = world({ missing: "satoshi", deposit: normal, askWithReply() { throw new Error("busy") } });
  w.read("lily");
  const left = w.missing;
  w.missing = "lily"; w.read("lily");
  check("search: the last name's Available goes while the new name is read; the same name read again stays", [left, w.missing], ["", "lily"]);

  check("search: Main.qml has no place left that takes an unread deposit for a free name",
    [/!\(root\.deposit !== null && root\.deposit\.tier === "locked"\)/.test(qml), qml.includes('visible: root.namesNet === "0.4" && root.missingState === "free"\n                        color: root.ink\n                        text: "Private names are off'),
      qml.includes("visible: (root.missingState === \"free\" || underway) && root.wallet.length > 0"), qml.includes("visible: root.missingState === \"free\" && root.wallet.length === 0"), qml.includes('actionLabel: root.missingState === "failed" ? "Check again" : ""')],
    [false, true, true, true, true]);
  check("search: another registry's short length is never used", [/if \(readFrom !== registry \+ " " \+ sequencer\) \{\s+lockedUpTo = 0/.test(qml), /askLater\("settings", \[\], function\(value\) \{\s+if \(readFrom !== registry/.test(qml)], [true, true]);
}

// A free name with an empty wallet: no price, and no way to get LEZ (2026-12-24, second round).
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const call = (f, ...a) => L[f] ? L[f](...a) : "none";
  const qp = { mode: "fee", base: "5000000", premium: "0", total: "5000000", label: "1 year" };
  const feeQ = { base_fee_exec: 8, base_fee_stor: 8, next_base_fee_exec_ceiling: 9, next_base_fee_stor_ceiling: 9 };
  check("register: a reply without a price is no price, never 0", [L.quotePrice({ mode: "fee", prices: {} }, "1y"), L.quotePrice({ mode: "deposit", deposit: null }, "1y"), L.registerPriceLine({ mode: "unconfigured", total: "0", label: "1 year" }, null, false)],
    [null, null, "This registry isn't open for registrations yet."]);
  check("register: what an empty account is short of", [call("registerNoFundsLine", qp, {}, feeQ), call("registerNoFundsLine", qp, {}, null), call("registerNoFundsLine", null, {}, feeQ)],
    ["Your account has 0 LEZ — needs about 13,761,104 LEZ (13,761,104 LEZ short).", "Your account has 0 LEZ — needs 5,000,000 LEZ and the network fee.", ""]);
  check("register: the site only on the public LEZ testnet", [call("registerSite", "0.4", "lez-0.4", true), call("registerSite", "0.4", "custom", true), call("registerSite", "0.3", "lez-0.3", true), call("registerSite", "0.4", "lez-0.4", false)],
    ["https://nameswallet.app/lns", "", "", ""]);
  const site = "https://nameswallet.app/lns";
  check("register: the site is offered for this name only when its free LEZ covers it", [/registers satoshinakamoto to your account/.test(call("getLezLine", "satoshinakamoto", site)), /registers satoshi/.test(call("getLezLine", "satoshi", site)), call("getLezLine", "satoshinakamoto", "")],
    [true, false, "Ask a friend to send you LEZ."]);
  check("register: Register is off without a price, and says why", [L.registerDisabledReason({ deposit: { mode: "fee" }, priceUnread: true }), (qml.match(/enabledNow: [^\n]*!root\.quoteLoading && root\.regQuoted !== null/g) || []).length], ["Registering waits for the price.", 2]);

  check("register: no price, so nothing is said to be needed or short", [/regQuoted !== null && wallet\.length > fromIndex \? regHeld\.balance : null, regQuoted !== null \? \{ deposit: regQuoted\.total, mode: regQuoted\.mode \} : null/.test(qml), qml.includes('visible: root.regBalanceState !== "checking" && !registerPrivCard.visible && root.regQuoted !== null && balLine !== ""')], [true, true]);

  const from = qml.indexOf("    function loadQuote("), text = qml.slice(from, qml.indexOf("\n    }\n", from) + 7).trim();
  const w = { missing: "satoshi", registerTerm: "1y", registerQuote: null, quoteLoading: false, quoteFailed: false, quoteAsk: 0, depositPatience: 60000, now: 0, asks: [], later: [], Logic: L, console: { log() {} },
    waitAgain: (m) => m === "busy", askLater(method, args, done, failed) { w.asks.push({ args, done, failed }) }, againAfter(ms, fn) { w.later.push(fn) } };
  w.Date = { now: () => w.now };
  w.loadQuote = new Function("w", `with (w) { return (${text}) }`)(w);
  const seen = () => [w.quoteLoading, w.quoteFailed, w.registerQuote !== null];
  w.loadQuote("satoshi", "1y"); w.asks[0].failed("busy");
  const waiting = seen();
  w.loadQuote("satoshi", "30d"); w.later.shift()(); w.asks[0].done({ mode: "fee", prices: { "1y": "1" } });
  const old = seen();
  w.now = 61000; w.asks[1].failed("busy");
  const ended = seen();
  w.loadQuote("satoshi", "30d"); w.asks[2].done({ mode: "fee", prices: { "30d": "5" } });
  check("register: a busy price is asked again for a minute, then said; an earlier term's answer is dropped; Check again works", [waiting, old, ended, seen(), w.asks.length], [[true, false, false], [true, false, false], [false, true, false], [false, false, true], 3]);

  const menu = (label) => qml.split("\n").filter((l) => new RegExp(`(Tab|Link) \\{.*(label|text): "${label}".*(current|color): `).test(l) && /root\.section === /.test(l));
  check("Register a name lights up Names in both menus, not Settings", [menu("Names").map((l) => /\|\| root\.registerShown/.test(l)), menu("Settings").map((l) => /&& !root\.registerShown/.test(l)), qml.includes('readonly property bool registerShown: registering && section === "settings"')],
    [[true, true], [true, true], true]);
}

// Restoring a wallet, and a name check that pulled the person to Search (2026-12-24, the journeys round).
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const call = (f, ...a) => L[f] ? L[f](...a) : "none";

  // Welcome: a phrase made on LEZ 0.4.1 gives the same account IDs; only an earlier LEZ's gives new ones.
  const welcome = call("welcomeRestoreLine", "0.4"), done = call("phraseRestoredLine", "0.4");
  check("restore: Welcome says which phrases give the same account IDs, and which give new ones",
    [/made on LEZ v0\.4\.1 comes back with the same account IDs/.test(welcome), /A phrase from an earlier LEZ \([^)]*\) gives new account IDs/.test(welcome), /NEW account IDs/.test(qml)], [true, true, false]);
  check("restore: the line after it says the same", [/made on LEZ 0\.4\.1[^.]*same account IDs/.test(done), /earlier LEZ gives new account IDs/.test(done)], [true, true]);
  check("restore: LEZ 0.3 keeps its own words", [/LEZ 0\.3/.test(call("welcomeRestoreLine", "0.3")), /same public accounts/.test(call("phraseRestoredLine", "0.3"))], [true, true]);
  check("restore: Main.qml shows both lines", [qml.includes("Logic.welcomeRestoreLine(root.namesNet)"), qml.includes("Logic.phraseRestoredLine(namesNet)")], [true, true]);
  check("restore: settings kept aside are said", [call("restoreKeptLine", { kept: "/w/wallet_config.json.before-restore" }), call("restoreKeptLine", { kept: null }), call("restoreKeptLine", null)],
    ["The settings file that was in the wallet folder is kept as wallet_config.json.before-restore.", "", ""]);

  check("kept tick: after a reopening nothing is sent by itself", [/msg_on_register/.test(qml), /function onRegistrationLanded\(name\) \{[^}]*registerTurnOnMessages\[name\] !== undefined\)\s+finishRegistrationMsg/.test(qml)], [false, true]);
  // One name held and no main name: offered, never made by itself (it can cost a fee).
  const one = [{ name: "satoshi" }], two = [{ name: "satoshi" }, { name: "lily" }];
  check("main name: offered for the only name held, once the names are read", [call("onlyNameNotMain", "", one, true), call("onlyNameNotMain", "", two, true), call("onlyNameNotMain", "satoshi", one, true), call("onlyNameNotMain", "", one, false), call("onlyNameNotMain", "", [], true)],
    ["satoshi", "", "", "", ""]);
  check("main name: the offer says its fee before the press", /may cost about 416,000/.test(call("onlyNameLine", "satoshi", { base_fee_exec: "8" })), true);
  const restores = ["restoreWallet", "restoreFromBackup"].map((f) => { const at = qml.indexOf(`    function ${f}(`); return qml.slice(at, qml.indexOf("\n    }\n", at)) });
  check("main name: set only by a press, never by a restore", [restores.some((t) => /setMain|set_main_name/.test(t)), /label: root\.mainNameSetting !== "" \? "Working…" : "Make main"; [^\n]*onPressed: root\.setMain\(root\.onlyName\)/.test(qml)], [false, true]);

  // The answer of a check lands where the person is: Search opens only while the register page is up.
  const body = (name) => { const at = qml.indexOf(`    function ${name}(`); return qml.slice(at, qml.indexOf("\n    }\n", at) + 7).trim() };
  const page = (more) => {
    const w = Object.assign({ section: "settings", registering: true, registerChecking: false, registerWait: "", registerTaken: "", registerFree: "", registerAsked: "", record: null, page: null, missing: "", tool: "", settingsOpen: false, gettingTokens: false,
      moduleBusy: "busy", moduleNoAnswer: "none", moduleMissing: "missing", bridgeReady: true, asks: [], later: [], shown: [], registerField: { text: "", forceActiveFocus() {} }, searchField: { text: "" }, L,
      logos: { callModuleAsync(m, f, a, done) { done(a[0]) } }, Logic: Object.assign({}, L, { normalizedReply: (raw) => ({ kind: "ok", value: raw }) }), console: { log() {} }, shownReply: () => "", readFailed: (m) => m, sayRead(m) { w.said = m }, say(m) { w.said = m },
      askLater(method, args, ok, failed) { w.asks.push({ method, args, ok, failed }) }, againAfter(ms, fn) { w.later.push(fn) }, busyDone() {},
      againWhileBusy(key, message, fn) { if (message !== "busy") return false; w.later.push(fn); return true },
      show(name) { w.shown.push(name); w.section = "search"; w.registering = false } }, more);
    Object.defineProperty(w, "registerShown", { get: () => w.registering && w.section === "settings", configurable: true });
    for (const f of ["checkRegister", "openRegister", "find"])
      w[f] = new Function("w", `with (w) { return (${body(f)}) }`)(w);
    return w;
  };
  let w = page();
  w.registerField.text = "satoshi"; w.checkRegister("satoshi"); w.asks[0].ok(null);
  check("register: a free name opens its registration while the page is up", [w.section, w.shown], ["search", ["satoshi"]]);
  w = page();
  w.registerField.text = "satoshi"; w.checkRegister("satoshi"); w.section = "messages"; w.asks[0].ok(null);
  const stayed = [w.section, w.shown, w.registerChecking];
  w.openRegister();
  check("register: the answer lands without changing tab, and is there on coming back", [stayed, w.registerFree, w.registerField.text], [["messages", [], false], "satoshi", "satoshi"]);
  w.registerField.text = "lily"; w.checkRegister("lily");
  check("register: a new check drops the last answer", w.registerFree, "");
  w = page();
  w.checkRegister("jef"); w.section = "messages"; w.asks[0].ok({ name: "jef" }); w.openRegister();
  check("register: a taken name is still said on coming back", [w.registerTaken, w.shown], ["jef", []]);
  w = page();
  w.checkRegister("jef"); w.section = "messages"; w.openRegister(); w.asks[0].ok(null);
  check("register: gone and back before the answer keeps what was typed", [w.registerField.text, w.shown], ["jef", ["jef"]]);
  w = page({ section: "messages", registering: false });
  w.registerTaken = "old"; w.openRegister(); w.openRegister();
  check("register: otherwise the page opens empty", [w.registerTaken, w.registerField.text], ["", ""]);
  const account = "CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk";
  w = page({ section: "search", registering: false, ask() { if (w.busy) throw new Error("busy"); return { name: "jef" } } });
  w.busy = true; w.find(account); w.section = "messages"; w.busy = false; w.later.shift()();
  const away = [w.section, w.shown.length];
  w.section = "search"; w.find(account);
  check("search: an account's name that comes late doesn't pull either", [away, w.shown], [["messages", 0], ["jef"]]);
  check("search: nor does a registration finishing", /if \(waiting !== "" && root\.section === "search"\)\s+root\.show\(waiting\)/.test(qml), true);
}

// 0.25.3: an address of the other chain is said at once, the phone app's account-and-public-key pair is paid,
// an unread name says why Send is off (with Check again), and only a name is "the name's public account".
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const fn = (start, end, name) => new Function("Logic", "env", "with (env) { return (" + qml.slice(qml.indexOf(start), qml.indexOf(end)).trim().replace("function " + name, "function") + ") }");
  // The Logos Blockchain receive address the phone app gave on 2026-12-26, pasted into a LEZ send.
  const LOGOS = "f44897ccd6a57235f4af3aa69d7ee2554b5ffc6d89cd09951eed82ff77de2e03";
  const A_LEZ = "That's a Logos Blockchain address, for LOGOS on the main chain, not a LEZ account. To send LEZ, ask for their LEZ Receive code (in their wallet: LEZ, then Receive; it starts with Public/); to send LOGOS to it, pick Logos Blockchain under From.";
  check("A: a 64-hex key in a LEZ send is a Logos Blockchain address (with or without 0x), with or without a chain key under From",
    [L.lezToChainKeyProblem(LOGOS, "LEZ", true), L.lezToChainKeyProblem(" 0x" + LOGOS.toUpperCase() + " ", "LEZ", true), L.lezToChainKeyProblem(LOGOS, "NAMES", false)],
    [A_LEZ, A_LEZ, "That's a Logos Blockchain address, for LOGOS on the main chain, not a LEZ account. To send NAMES, ask for their LEZ Receive code (in their wallet: LEZ, then Receive; it starts with Public/)."]);
  check("A: only exactly 64 hex is taken for one; names, accounts and initial keys are not",
    [LOGOS.slice(1), LOGOS + "0", "alice", "00" + LOGOS, "Public/C23hoo3Y1qZi3NQkjZzv2NgyhT9DNsyYhKzFQ4PxhnVY", "x" + LOGOS].map((t) => L.lezToChainKeyProblem(t, "LEZ", true)), ["", "", "", "", "", ""]);
  check("A: parseRecipient never reads a bare 64-hex as a name or a key; a token send says the same, not \"A name is 1-32…\"",
    [L.parseRecipient(LOGOS).kind, L.parseRecipient(LOGOS).chainKey, L.parseRecipient(LOGOS, { acceptBarePublic: true }).error.startsWith("That's a Logos Blockchain address"), L.tokenToProblem(LOGOS, "9ANdXnWBPygeh3mJEDqAtk2AHG6uzZATeyUNyfvZBRVJ").startsWith("That's a Logos Blockchain address")],
    ["invalid", true, true, true]);
  const sendProblem = fn("    function sendProblem() {", "    /// Why the account Send pays from can't pay", "sendProblem");
  const lezEnv = (to, amount, chainRow) => ({ sendToResolved: () => to, sendAmount: { text: amount }, sendKind: "lez", sendFromHas: (k) => k === "chain" && chainRow, sendKnown: null, sendTitle: "LEZ" });
  check("A: Main.qml sendProblem says it as soon as To is pasted (no amount yet), so Review and the name lookup never start",
    [sendProblem(L, lezEnv(LOGOS, "", true))(), sendProblem(L, lezEnv(LOGOS, "1000", false))().endsWith("it starts with Public/)."), sendProblem(L, lezEnv("alice", "", true))(),
      /function sendReview\(\) \{\n\s*if \(sendProblem\(\) !== ""/.test(qml)],
    [A_LEZ, true, "", true]);
  check("A: a token send names the token", sendProblem(L, { sendToResolved: () => LOGOS, sendAmount: { text: "" }, sendKind: "token", sendFromHas: () => false, sendKnown: { symbol: "NAMES" }, sendTitle: "Names" })().includes("To send NAMES, ask"), true);

  // B: a LEZ account in a Logos Blockchain send.
  const v = JSON.parse(readFileSync(new URL("../gateway/app-src/vectors/vectors-0.4.1.json", import.meta.url), "utf8")).keys;
  const one = v.one, id = one.accountId;
  const B = "That's a LEZ account, not a Logos Blockchain address. To send LEZ to it, pick a LEZ account under From.";
  check("B: a LEZ account in a chain send says so: Public/, Private/, lez:, lezpay:, a bare ID, an ID with a key, an initial key",
    ["Public/" + id, "Private/" + id, "lez:" + id, "lezpay:" + id + "+" + one.initialKey, id, "Public/" + id + " " + one.initialKey, id + " " + one.publicKeys[0], one.initialKey].map((t) => L.chainToProblem(t)),
    Array(8).fill(B));
  check("B: no LEZ account under From: no From hint; keys and names still go",
    [L.chainToProblem("Public/" + id, { lezFrom: false }), L.chainToProblem(LOGOS), L.chainToProblem("0x" + LOGOS), L.chainToProblem("abcdefghijkmnopqrstuvwxyzabcdefg"), L.chainToProblem("alice")],
    ["That's a LEZ account, not a Logos Blockchain address. LOGOS can't be sent to it.", "", "", "", ""]);
  const chainEnv = (to, amount, lezRow) => ({ sendToResolved: () => to, sendAmount: { text: amount }, sendKind: "chain", sendFromHas: (k) => k === "lez" && lezRow, sendKnown: null, sendTitle: "Logos Blockchain" });
  check("B: Main.qml sendProblem says it at once in a chain send", [sendProblem(L, chainEnv("Public/" + id, "", true))(), sendProblem(L, chainEnv(LOGOS, "", true))()], [B, ""]);

  // C: the phone app's Receive gives `Public/<id> <64-hex public key>`. On LEZ 0.4.1 the initial key is
  // 00 ‖ sha256(KeyCommitment prefix ‖ key) (vectors made by the LEZ crates: every account, every nonce).
  const versions = JSON.parse(readFileSync(new URL("../networks/lez-versions.json", import.meta.url), "utf8"));
  const build = versions.versions[versions.build];
  check("C: the key commitment prefix is the version table's", [build && build.prefixes.key_commitment_schnorr, L.publicKeyInitialKey("00".repeat(32)).length], ["/LEE/v0.3/KeyCommitment/Schnorr/", 66]);
  check("C: publicKeyInitialKey gives the crates' key state for every account and nonce, and that initial key derives the account",
    Object.keys(v).map((k) => [JSON.stringify(v[k].publicKeys.map(L.publicKeyInitialKey)) === JSON.stringify(v[k].keyStates), L.keyAccountId(L.publicKeyInitialKey(v[k].publicKeys[0])) === v[k].accountId]),
    Object.keys(v).map(() => [true, true]));
  check("C: a real account and its 64-hex public key is paid by that account's initial key (Public/ or not, any case)",
    ["Public/" + id + " " + one.publicKeys[0], id + " " + one.publicKeys[0].toUpperCase()].map((t) => L.parseRecipient(t, { acceptBarePublic: true })),
    Array(2).fill({ kind: "initial_key", account: id, publicAccount: "Public/" + id, key: one.initialKey }));
  check("C: another account's public key, or this account's later key, is refused with the mismatch line",
    [v.seven.publicKeys[0], one.publicKeys[1]].map((k) => L.parseRecipient("Public/" + id + " " + k).error),
    Array(2).fill("That initial key belongs to another account than the one before it. Ask for them again."));
  check("C: a bare 64-hex public key alone is not a key (it stays the Logos Blockchain case); the pair is an account, never a name",
    [L.parseRecipient(one.publicKeys[0]).kind, L.parseRecipient(one.publicKeys[0]).chainKey, L.recipientReviewLabel("Public/" + id + " " + one.publicKeys[0])],
    ["invalid", true, "Account " + id.slice(0, 4) + "…" + id.slice(-4) + " (from its initial key)"]);

  // D: a name whose account couldn't be read says Send is off, and offers Check again.
  const unknown = { name: "alice", account: "", state: "unknown" };
  check("D: the unread line matches the grey Send button, for LEZ and tokens",
    [L.sendNameAccountLine(unknown), L.tokenToNameLine(unknown, "NAMES"), L.sendCanConfirm("", "lez", unknown, true, null)],
    ["Couldn't read alice's account just now, so this can't be sent yet. Check again in a moment.", "Couldn't read alice's account just now, so this can't be sent yet. Check again in a moment.", false]);
  const checkAgain = fn("    function sendNameCheckAgain() {", "    /// What is being sent right now, in one line", "sendNameCheckAgain");
  const asked = [], dEnv = { sendNameAccount: unknown, resolveSendName: (n) => asked.push([n, dEnv.sendNameAccount.state]) };
  checkAgain(L, dEnv)();
  const okEnv = { sendNameAccount: { name: "bob", account: "7tMz", state: "ok" }, resolveSendName: (n) => asked.push(n) };
  checkAgain(L, okEnv)();
  check("D: Check again shows Reading at once and reads the name again; it is offered only while unread",
    [asked, L.sendNameAccountLine(dEnv.sendNameAccount), L.sendConfirmLabel("", "lez", dEnv.sendNameAccount),
      /visible: root\.sendKind !== "chain" && root\.sendNameAccount !== null && root\.sendNameAccount\.state === "unknown"\n\s*label: "Check again"\n\s*strong: true\n\s*onPressed: root\.sendNameCheckAgain\(\)/.test(qml)],
    [[["alice", "reading"]], "Reading alice…", "Checking alice…", true]);

  // E: "the name's public account" only for a name.
  const isAccount = new Function("Logic", "return " + qml.slice(qml.indexOf("function payIsAccount(to)"), qml.indexOf("/// Why the account or initial key in the Pay field")))(L);
  const seen = fn("    function sendSeen() {", "    /// How long it takes, in one line.", "sendSeen");
  const seenOf = (text, resolved) => seen(L, { sendKind: "lez", sendUsesPublic: () => true, sendTo: { text }, sendToResolved: () => resolved, payIsAccount: isAccount, sendToName: () => !isAccount(resolved), sendFromPrivate: false })();
  check("E: a name goes to the name's public account; an account or a key to that public account",
    [seenOf("alice", "alice"), seenOf("Public/" + id, "Public/" + id), seenOf(one.initialKey, one.initialKey), seenOf("Public/" + id + " " + one.publicKeys[0], one.initialKey)],
    ["Public: it goes from your public account to the name's public account. Everyone can see who paid whom, and how much.",
      ...Array(3).fill("Public: it goes from your public account to that public account. Everyone can see who paid whom, and how much.")]);
}

// Names 0.26.2.
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");

  // The app that asked: only something with a window is launched, and the person reads its name.
  const engine = { app: "somewhere_module", app_about: { window: "somewhere_ui", title: "Somewhere" } };
  check("back to the app: an engine's own window, never the engine",
    [L.returnApp(engine, 0), L.returnApp({ ...engine, app_about: { window: "", title: "" } }, 0), L.returnApp({ app: "somewhere_module", app_about: null }, 0), L.returnApp({ app: "somewhere_module" }, 0),
      L.returnApp({ app: "chunktech", via: "intent", app_about: null }, 0), L.returnApp({ ...engine, app_about: { window: "names_ui" } }, 0)],
    ["somewhere_ui", "", "", "", "chunktech", ""]);
  const titles = L.appTitlesWith({}, [engine, { app: "old_ui" }, null, { app: "names_ui", app_about: { title: "Evil" } }]);
  check("app names: from what the module read, the id without one, never over Names' own or a phone",
    [L.appLabel("somewhere_module", titles), L.appLabel("old_ui", titles), L.appLabel("names_ui", titles), L.appLabel("somewhere_module"), L.appLabel("phone:0123456789abcdef", { "phone:0123456789abcdef": "Vest" })],
    ["Somewhere", "old_ui", "Names Wallet", "somewhere_module", "Your phone"]);
  check("app names: nothing new keeps the object; a name that went away goes",
    [L.appTitlesWith(titles, [engine]) === titles, L.appLabel("somewhere_module", L.appTitlesWith(titles, [{ ...engine, app_about: { window: "", title: "" } }]))], [true, "somewhere_module"]);
  const who = new Function("Logic", "appShown", qml.slice(qml.indexOf("    function appWho(app) {"), qml.indexOf("    Timer {\n        id: returnTimer")) + "; return appWho")(L, (a) => L.appLabel(a, titles));
  check("the sheet: the name in the title, the module id in \"Asked by the app\"",
    [who("somewhere_module"), who("old_ui"), /return Logic\.isPhoneApp\(app\) \? .* : Logic\.appLabel\(app, appTitles\)/.test(qml), (qml.match(/appTitles = Logic\.appTitlesWith\(appTitles, value\)/g) || []).length],
    ["“Somewhere” (somewhere_module)", "“old_ui”", true, 2]);

  // The faucet: a claim of ours that hasn't shown is on its way, a second one is refused.
  const used = L.faucetReply({ ok: false, code: "already_used", reason: "This account already got its free test LEZ: once per account, ever." }, L.grouped);
  const T = 1800000000000;
  const first = L.faucetClaimStart(null, "0", T);
  const sent = L.faucetUnanswered(first, T);
  const again = L.faucetClaimStart(sent, "0", T + 540000);
  const calm = L.faucetAnswered(used, again, T + 540000);
  check("faucet: asked again before it shows, it says sent and on its way, and goes on watching",
    [first, sent.claimAt, again, calm.kind, calm.line, calm.watchUntil > T + 540000, /already got|once per account/.test(calm.line)],
    [{ before: "0", claimAt: 0, earlier: false }, T, { before: "0", claimAt: T, earlier: true }, "waiting", L.FAUCET_SENT_LINE, true, false]);
  check("faucet: a real second claim is refused in the faucet's words",
    [used, L.faucetClaimStart({ claimAt: 0 }, "5", T), L.faucetClaimStart(sent, "5", T + L.FAUCET_CLAIM_KEEP_MS)].map((x) => x.kind || x.earlier).concat(
      [L.faucetAnswered(used, L.faucetClaimStart(null, "5", T), T).kind, L.faucetAnswered(used, L.faucetClaimStart(null, "5", T), T).line, L.faucetAnswered(used, L.faucetClaimStart(null, "5", T), T).watchUntil]),
    ["problem", false, false, "problem", used.line, 0]);
  const me = "Public/me";
  const read = (native) => ({ read: { accounts: [{ account: me, found: native !== null, native: native }] } });
  const wallet = [{ account: me, balance: "30000000" }];
  check("faucet: an old \"not on the chain\" read doesn't hide the balance the wallet has",
    [L.bridgeNetNativeFor(read(null), me, wallet), L.bridgeNetNativeFor(read(null), me, []), L.bridgeNetNativeFor(read("7"), me, wallet)], ["30000000", "0", "7"]);
  const state = (st, net, w, now) => { const got = L.reconcileFaucetStates({ [me]: st }, net, w, now); return (got.next || got.state || got)[me]; };
  const arrived = state(calm, read(null), wallet, T + 555000);
  const late = state(calm, read(null), [], calm.watchUntil);
  check("faucet: it is told when it arrives, and after the window it says so without a refusal",
    [arrived.line, arrived.kind, late.line, late.kind, late.claimAt, state(late, read("30000000"), [], calm.watchUntil + 60000).line],
    ["Arrived: +30,000,000 LEZ.", "done", L.FAUCET_LATE_LINE, "waiting", T, "Arrived: +30,000,000 LEZ."]);

  // A registration whose step 1 was on the chain and is not any more.
  const refused = { name: "bob", owner: "Public/me", term: "1", landed: false, may_land: false, refused: { fee: "562296", block: 33593, replaced: true }, ready_at: 5 };
  const gone = { name: "bob", owner: "Public/me", landed: false, may_land: true, gone: true, ready_at: 5 };
  check("register: what happened and what it cost",
    [L.registerProgressLine(refused), L.registerRefusedLine({ refused: { fee: "9" } }), L.registerProgressLine(gone), L.registerProgressLine({ ...gone, may_land: false })],
    ["Step 1 of 2 was on the chain, but the network replaced that block and didn't take the step the second time. Its network fee of 562,296 LEZ was charged; nothing else was. Register it again.",
      "The chain refused step 1 of 2. Its network fee of 9 LEZ was charged; nothing else was. Register it again.",
      "Step 1 of 2 was on the chain, but the network replaced that block. Names is watching for it to come back; nothing to do yet.",
      "Step 1 of 2 was on the chain, but the network replaced that block and it hasn't come back. Register it again."]);
  check("register: an entry that is gone from the list never says more than is known",
    [L.registerDroppedLine("bob", [{ name: "bob", free: true }]), L.registerDroppedLine("bob", [{ name: "bob", free: false }]), L.registerDroppedLine("bob", [])],
    ["bob: step 1 of 2 never got onto the chain, so nothing was charged. Register it again.", "bob: step 1 of 2 never got onto the chain. Register it again.", "bob: its registration ended without finishing. Register it again."]);
  check("register: again only when it can't land any more; no step 2 and no more reads for a refused one",
    [L.registerCanRepeat(refused), L.registerCanRepeat(gone), L.registerCanRepeat({ ...gone, may_land: false }), L.registerCanRepeat({ ...refused, owner: "" }),
      L.revealNext([refused, gone], 10, 0, 1, {}), L.pendingReadDue(null, [refused]), L.pendingReadDue(null, [gone]), L.pendingRowSummary(refused, {}).canRepeat === true],
    [true, false, true, false, null, false, true, true]);
  check("register: history doesn't call a step done while it is looked for again",
    [L.activityLine({ kind: "name_commit", state: "sending", replaced: true, name: "bob", at: 1 }, 2).title, L.activityLine({ kind: "name_commit", state: "done", name: "bob", at: 1 }, 2).title],
    ["Checking step 1 again for bob", "Committed bob"]);
  check("register: \"Register again\" is one press, on My names, Settings and a finished row",
    [(qml.match(/label: .*"Working…" : "Register again"/g) || []).length === 3, (qml.match(/registerAgain\(/g) || []).length >= 4, qml.includes("Logic.registerDroppedLine(")], [true, true, true]);

  // One approval for an app that writes a text entry.
  check("set_text without access: the sheet says what approving tells and gives",
    [L.setTextAccessLine({ kind: "set_text", quiet: true, main_name: true, granted: [] }), L.setTextAccessLine({ kind: "set_text", quiet: true, granted: ["a"] }), L.setTextAccessLine({ kind: "set_text" }), L.setTextAccessLine({ kind: "call", quiet: true })],
    ["The app isn't told which name this is unless you approve. Approving writes this one entry; the app gets no access to your accounts.", "Approving writes this one entry; the app gets no new access.", "", ""]);

  // While the name is being read: a calm line, no error, nothing to approve yet.
  const reading = { id: "r1", kind: "set_text", quiet: true, main_name: true, name: "", point_checking: true, choices: [], granted: [] };
  check("set_text: a name being read is a wait, not a problem",
    [L.setTextCheckingLine(reading), L.setTextCheckingLine({ ...reading, main_name: false, name: "bob" }), L.setTextCheckingLine({ ...reading, point_checking: undefined }),
      L.approveWhy({ request: reading, chosen: [] }), L.canApprove({ request: reading, chosen: ["Public/a"] }), L.canApprove({ request: { ...reading, point_checking: undefined }, chosen: ["Public/a"] }),
      L.approveWhy({ request: { ...reading, point_checking: undefined, point_error: "x" }, chosen: [] })],
    ["Checking your main name…", "Checking your name…", "", "", false, true, "No account can be used for it yet (see above)."]);
  check("set_text: the sheet's red line, dash row and Pay from wait for the read",
    [/kind: "problem"\n\s*text: sheetBody\.kind === "set_text" && sheetBody\.request\.point_error/.test(qml), (qml.match(/Logic\.setTextCheckingLine\(sheetBody\.request\)/g) || []).length, qml.includes('visible: sheetBody.kind !== "set_text" || !!(sheetBody.request.display || sheetBody.request.name)')], [true, 4, true]);

  // "Binding loop for picked": the bubble's length comes from the text, not from the Text item.
  const picked = qml.slice(qml.indexOf("picked:"), qml.indexOf("picked:") + 400);
  check("messages: what is picked doesn't read the bubble it changes", [picked.includes("Logic.msgBodyText(modelData.text).length"), picked.includes("bubbleText.length")], [true, false]);
  check("a reveal that is refused as busy says the module's reason in the log", qml.includes('console.log("names_ui: reveal:", message, why || "")'), true);
}

// Names 0.26.10: money that arrived shows when the person asks, and a balance says when it was read.
{
  const L = await import("./qml/logic.mjs");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const clock = (t) => "t" + t;
  const row = (account, read_at, more) => ({ account: "Public/" + account, found: true, native: "5", read_at, height: read_at * 10, ...more });
  const status = (accounts, main, error) => L.bridgeNetStatus({ read: { read_at: 900, height: 9000, accounts }, error: error || null }, clock, "", { unread: 0, of: accounts.length }, main).line;
  check("Updated: the rows' own times, never the round's", [
    status([row("A", 500, { kept: true })], "Public/A"),
    status([row("A", 500, { kept: true }), row("B", 900)], "Public/A"),
    status([row("A", 500, { kept: true }), row("B", 900), row("C", 700)], "A"),
    status([row("A", 500), row("B", 500)], "Public/A"),
    status([row("A", undefined, { kept: true, height: undefined })], "Public/A"),
    status([row("A", undefined, { kept: true }), row("B", 900)], "Public/A"),
    status([row("A", 500), row("B", 900)], "Public/A", "down"),
    status([row("A", 500), { account: "Public/B", unread: true }], "Public/A"),
  ], ["Updated t500 · block 5,000", "Main account updated t500 · block 5,000. Other accounts: t900.", "Main account updated t500 · block 5,000. Other accounts: between t700 and t900.",
    "Updated t500 · block 5,000", "Updated some time ago", "Main account updated some time ago. Other accounts: t900.", "Can't reach the LEZ testnet now. Showing what it said between t500 and t900.", "Updated t500 · block 5,000"]);
  check("Updated: LEZ read later counts when the account holds nothing else", [
    L.rowReadAt(row("A", 500, { native_at: 800 })), L.rowReadAt(row("A", 500, { native_at: 800, tokens: [{ amount: "1" }] })), L.rowReadAt(row("A", 500, { native_at: 800, canonical: [{ amount: "1" }] })), L.rowReadAt({ unread: true, read_at: 5 }),
    status([row("A", 500, { native_at: 800 })], "Public/A")], [800, 500, 500, 0, "Updated t800"]);
  check("newestBalance: the newer read counts", [
    L.newestBalance({ balance: "5", at: 10 }, { balance: "9", at: 20 }), L.newestBalance({ balance: "5", at: 30 }, { balance: "9", at: 20 }), L.newestBalance({ balance: "5" }, { balance: "9", at: 20 }),
    L.newestBalance(null, { balance: "0", at: 1 }), L.newestBalance({ balance: "5", at: 3 }, { balance: null, at: 9 }), L.newestBalance(null, null)],
    [{ balance: "9", at: 20 }, { balance: "5", at: 30 }, { balance: "9", at: 20 }, { balance: "0", at: 1 }, { balance: "5", at: 3 }, { balance: null, at: 0 }]);
  check("a wallet with an account not read yet isn't said to be empty", [
    L.walletProblemOf([{ balance: "0", funded: false }, { balance: null, funded: false }]), L.walletProblemOf([{ balance: "0", funded: false }]), L.walletProblemOf([{ balance: null, funded: false }, { balance: "5", funded: true }]), L.walletProblemOf([]), L.walletRecheckMs(L.WALLET_NOT_READ, 0)],
    [L.WALLET_NOT_READ, L.WALLET_NO_FUNDS, "", L.WALLET_NO_FUNDS, 180000]);
  check("register: too little is said only after the payer was read again", [
    L.registerBalanceState(true, null), L.registerBalanceState(false, null), L.registerBalanceState(false, { reading: true, settled: true, ok: true }), L.registerBalanceState(false, { settled: true, ok: true }), L.registerBalanceState(false, { settled: true, ok: false }),
    L.registerKeptLine(7, clock), L.registerKeptLine(0, clock)],
    ["enough", "checking", "checking", "short", "kept", "The network didn't answer just now: that is what the account held at t7.", "The network didn't answer just now, so this may be out of date."]);
  const at = (o) => L.registerLook({ person: false, looksShort: false, key: "bob|Public/A", term: "1y", looks: {}, checkedMs: -1, payer: "Public/A", firstPayer: "", byHand: false, ...o });
  const seen = { "bob|Public/A": true, "bob|Public/A|1y": true };
  check("register: the payer is read when the page opens and once before each \"too little\", never again for a fee, a price or a reloaded list", [
    at({}).act, at({ looksShort: true }).act, at({ looksShort: true, checkedMs: 2000 }).act,
    // 10 minutes later: the fee changed and it looks short again, the price was read again, the list was empty and came back.
    at({ looks: seen, looksShort: true, checkedMs: 600000, firstPayer: "Public/A" }).act, at({ looks: seen, checkedMs: 600000, firstPayer: "Public/A" }).act,
    // Another term that looks too dear; the person's own press; the app's own change of payer, and the person's.
    at({ looks: seen, looksShort: true, term: "5y", checkedMs: 600000, firstPayer: "Public/A" }).act, at({ person: true, looks: seen, looksShort: true, checkedMs: 1 }).act,
    at({ key: "bob|Public/B", payer: "Public/B", firstPayer: "Public/A", looks: seen }).act, at({ key: "bob|Public/B", payer: "Public/B", firstPayer: "Public/A", looks: seen, byHand: true }).act],
    ["read", "read", "fresh", "keep", "keep", "read", "read", "keep", "read"]);
  check("register, the line under the paying account (0.26.11)", [
    L.registerHeldLine("short", false, { ok: true, asked: true }, 7, clock), L.registerHeldLine("kept", false, { ok: false, asked: true }, 7, clock),
    L.registerHeldLine("kept", false, { ok: false, asked: false }, 7, clock), L.registerHeldLine("checking", false, {}, 7, clock), L.registerHeldLine("short", true, {}, 7, clock),
    L.registerHeldLine("enough", false, { ok: true, asked: true, byPerson: true }, 7, clock), L.registerHeldLine("enough", false, { ok: true, asked: true }, 7, clock), L.registerHeldLine("idle", false, {}, 7, clock)],
  ["Too little for this. Read at t7.", "Too little for this. The network didn't answer just now: that is what the account held at t7.", "Too little for this. Read at t7.", "Checking…", "Checking…", "Enough for this. Read at t7.", "", ""]);
  check("register, the line of an account with nothing in it (0.26.11)", [
    L.registerEmptyHeldLine(false, { ok: true, asked: true }, { balance: "0", at: 7 }, true, clock), L.registerEmptyHeldLine(true, {}, { balance: "0", at: 7 }, true, clock),
    L.registerEmptyHeldLine(false, { ok: false, asked: true }, { balance: "0", at: 7 }, true, clock), L.registerEmptyHeldLine(false, { ok: false, asked: true }, { balance: null, at: 0 }, true, clock),
    L.registerEmptyHeldLine(false, { ok: false, asked: true }, { balance: null, at: 0 }, false, clock)],
  ["Your account holds 0 LEZ. Read at t7.", "Checking…", "Your account holds 0 LEZ. The network didn't answer just now: that is what the account held at t7.",
    "Your account holds 0 LEZ. The network didn't answer just now, so this may be out of date.", "The network didn't answer, so what your account holds isn't known yet."]);
  // Basecamp's Qt 6.9.2 crashes, or loses an entry, when an object's keys are deleted (0.26.12): no app file may.
  {
    const dir = new URL("./qml/", import.meta.url), files = readdirSync(dir, { recursive: true }).map(String).filter((f) => /\.(qml|mjs|js)$/.test(f));
    const DELETES = /(^|[^.\w$])delete(?=\s*[([]|\s+[\w$])|\bdeleteProperty\b/;
    const found = files.flatMap((f) => readFileSync(new URL(f, dir), "utf8").split("\n").map((line, n) => [f + ":" + (n + 1), line.replace(/(^|\s)\/\/.*$/, "").replace(/"(\\.|[^"\\])*"/g, '""')])
      .filter(([, line]) => DELETES.test(line) || /(^|[^.\w$])delete\s*$/.test(line)).map(([at, line]) => at + " " + line.trim()));
    check("no app file deletes a key of an object", [files.includes("Main.qml") && files.includes("logic.mjs") && files.length > 8, found], [true, []]);
    check("the test sees each way to write it, and lets a Map be", ["delete a[b]", "delete a.b", "if (x) delete(a[b])", "x = 1; delete a[b]", "Reflect.deleteProperty(a, b)", "asks.delete(id)", "deleted = a[b]"].map((l) => DELETES.test(l)), [true, true, true, true, true, false, false]);
    const old = { a: 1, 2: "two", c: undefined };
    check("withoutKey copies", [L.withoutKey(old, "a"), old, L.withoutKey(old, 2), L.withoutKey(null, "a"), L.withoutKey(old, "z") !== old], [{ 2: "two", c: undefined }, { a: 1, 2: "two", c: undefined }, { a: 1, c: undefined }, {}, true]);
  }
  check("register, an app-made change of payer: its balance says its time, nothing was asked", L.registerKeptLine(7, clock, false), "Read at t7.");
  check("register: why Register is off while the account is read", [L.registerDisabledReason({ shortfallEnough: false, balanceChecking: true }), L.registerDisabledReason({ shortfallEnough: false })], ["Checking what the account holds…", ""]);
  const empty = { unfunded: true, text: "Your public account has no LEZ yet." };
  check("register without a funded account: nothing is said of a balance nobody read", [
    L.registerEmptyText(empty, L.WALLET_NO_FUNDS, "0"), L.registerEmptyText(empty, L.WALLET_NOT_READ, "0"), L.registerEmptyText(empty, L.WALLET_NOT_READ, null), L.registerEmptyText(empty, "The wallet module is not running.", null), L.registerEmptyText({ text: "No wallet" }, "", null)],
    [empty.text, empty.text, "The network didn't answer, so what your account holds isn't known yet.", "The wallet module is not running.", "No wallet"]);
  const call = { kind: "call", fee: { at_most: "5", about: "1" } };
  const net = (r) => ({ read: { accounts: [r] } });
  check("an app's call: an account not read yet isn't said to hold 0", [
    L.callFeeShortfall(call, ["Public/A"], null, "0.4", net({ account: "Public/A", unread: true, found: false, native: "0" }), null, null),
    (L.callFeeShortfall(call, ["Public/A"], null, "0.4", net({ account: "Public/A", found: true, native: "2" }), null, null) || {}).account], [null, "Public/A"]);
  check("lezReadAt and accountReadAt: the LEZ's time, and the whole row's", [L.lezReadAt(net(row("A", 5, { native_at: 9 })).read, "A"), L.accountReadAt(net(row("A", 5, { native_at: 9 })).read, "Public/A"), L.accountReadAt(net({ account: "Public/A", unread: true, read_at: 5 }).read, "A"), L.accountReadAt(null, "A")], [9, 5, 0, 0]);
  check("Refresh reads the account on show alone; the register page reads its payer by account, never by its place in the list", [
    qml.includes('onPressed: root.refreshPressed("") }'), (qml.match(/askLater\("wallet_check"/g) || []).length,
    qml.includes("checkAccount(payer, function(ok) {"), qml.includes("Logic.payingIndex(wallet, payerAccount)"),
    /kind: "problem"\n\s*text: root\.regShortfall\.line/.test(qml) && /visible: registerPublicPanel\.tooLittle\n/.test(qml),
    /running:[^\n]*(checkAccount|regLook|refreshPressed)/.test(qml)], [true, 1, true, true, true, false]);
}

process.exit(failures ? 1 : 0);

// 0.19.20 (Jef, 2026-12-05): names already on LEZ 0.4.1 are not listed for moving; versions, not "old chain".
{
  const rows = Logic.handoverRows(["jefmacbook", "yeag", "nameswallet", "macbookjef"],
    { jefmacbook: "done", yeag: "elsewhere", nameswallet: "waiting", macbookjef: "missing" }, {})
  const shown = Logic.handoverShown(rows)
  check("handover: names on LEZ 0.4.1 (this wallet or another) are left out and counted",
    [shown.rows.map(r => r.name), shown.already], [["nameswallet", "macbookjef"], 2])
  check("handover: lines name the version",
    rows.map(r => r.line), ["Moved: yours on LEZ 0.4.1", "On LEZ 0.4.1, held by another wallet", "Not moved yet", "Not on LEZ 0.4.1 (it wasn't ported)"])
  const qml = fs.readFileSync(path.join(__dirname, "qml/Main.qml"), "utf8")
  check("handover card: no \"old chain\" in what the user reads, account boxes from a stable list",
    [/handoverNote = "[^"]*old chain/.test(qml), /text: "[^"]*old (test )?chain/.test(qml), qml.includes("model: root.handoverAccountsShown")], [false, false, true])
}
