// ChunkTech: store a file or folder permanently on LEZ via lez-chunk and point an LNS name at it.
//
// Chunking, zstd compression, lez-chunk v2 instructions, # lns-links/1 folder lists, and pending
// state live in ChunkTech's own `chunktech_core` module. A file is paid through any LEZ wallet by
// the Basecamp intent `lez.transactions.send` (LEZ-INTENT-SPEC v1, 0.5.0); a bigger file, a folder
// and the LNS name use Names Wallet's generic `calls` and `set_text` requests (WALLET-API.md v1)
// when it is installed. ChunkTech never sees a wallet key.
//
// Left-aligned column using the shared kit (./kit), matching Names Wallet and Testimonial.

import QtQuick
import QtQuick.Layouts
import Logos.Theme
import "logic.mjs" as Logic
import "kit"

Item {
    id: root
    property Look look: Look {}

    // ── Wallet / module state ────────────────────────────────────────────────────────
    readonly property bool bridgeReady: typeof logos !== "undefined" && !!logos.callModuleAsync
    property var walletInfo: ({ ready: false, outdated: false, on04: true, host: "", lezChunk: Logic.DEFAULT_CHUNK_PROGRAM, warning: "" })
    property string moduleVersion: ""
    property string coreVersion: ""
    property bool walletConnected: false
    property string configError: ""
    // Names Wallet missing or not answering at start: ChunkTech can't sign anything without it.
    property bool namesMissing: false
    property string namesNote: ""
    property string installNote: ""
    property bool configChecking: false
    property real clockNow: Date.now()

    // ── Step 1: Store a file or folder on LEZ (via chunktech_core + Names `calls`) ───
    property string filePath: ""
    property bool folderMode: false
    property string customMime: ""
    property bool showMimeField: false
    property bool storeAsking: false
    property string uploadId: ""
    property string storeRequestId: ""
    property var storeRequest: null
    property string storeError: ""
    property bool storePollBusy: false
    // A store sent through the `lez.transactions.send` intent: {plan, step, txs, fee, prep}.
    property var intentRun: null
    // The last request sent that way and its answer, {params, answer, sent, answered}: for support and tests.
    property var lastIntent: null
    property bool intentTickBusy: false
    // The LNS name the wallet approved with the store (`then`, Names 0.24.1): its set_text needs
    // no second approval (Jef, 2026-12-15: "then it did a second sig for the NAMES thats stupid").
    property string followUpName: ""
    // Waiting for the person to give ChunkTech access in Names Wallet: {request, until, onReady, onFail, button, where}.
    property var accessWait: null
    property bool accessBusy: false
    property string accessNote: ""

    // Stored file result (CID, or manually pasted CID / lezchunk:<hex> / bare hex)
    property string storedAddress: ""
    property string storedFilename: ""
    property int storedSize: 0
    property int storedPieces: 0
    property string storedFeeSpent: ""
    property bool pasteMode: false
    property string pasteInput: ""
    property string pasteError: ""

    // ── Step 2: Register / point an LNS name (via chunktech_core + Names `set_text`) ─
    property string nameInput: ""
    property bool pointAsking: false
    property string pointRequestId: ""
    property var pointRequest: null
    property string pointError: ""
    property bool pointPollBusy: false
    property string pointedName: ""

    // ── Clipboard feedback ───────────────────────────────────────────────────────────
    property string copiedTag: ""

    readonly property bool storeWaiting: storeRequestId !== "" && (storeRequest === null || storeRequest.state === "pending" || storeRequest.state === "running")
    readonly property bool pointWaiting: pointRequestId !== "" && (pointRequest === null || pointRequest.state === "pending" || pointRequest.state === "running")
    readonly property bool anyWaiting: storeWaiting || pointWaiting
    readonly property string fileProblem: filePath === "" ? "" : (folderMode ? Logic.folderPathProblem(filePath) : Logic.filePathProblem(filePath))
    readonly property string nameValidation: nameInput === "" ? "" : Logic.nameProblem(nameInput)

    // ── Module calls (`chunktech_core` for ChunkTech logic, `names` for signing) ─────

    function callCore(method, args, done, failed, timeoutMs) {
        if (!bridgeReady) {
            if (failed) failed("ChunkTech needs to run inside Basecamp with ChunkTech Core installed.")
            return
        }
        logos.callModuleAsync("chunktech_core", method, args, function(reply) {
            var res = Logic.replyKind(reply)
            if (res.kind === "ok") {
                if (done) done(res.value)
            } else {
                if (failed) failed(res.error || "ChunkTech Core didn't answer.", res.kind === "busy")
            }
        }, timeoutMs || 30000)
    }

    function callNames(method, args, done, failed, timeoutMs) {
        if (!bridgeReady) {
            if (failed) failed("ChunkTech needs to run inside Basecamp with Names Wallet installed.")
            return
        }
        logos.callModuleAsync("names", method, args, function(reply) {
            var res = Logic.replyKind(reply)
            if (res.kind === "ok") {
                if (done) done(res.value)
            } else {
                if (failed) failed(res.error || "Names Wallet didn't answer.", res.kind === "busy", res.kind)
            }
        }, timeoutMs || 30000)
    }

    function openNamesWallet() {
        if (typeof logos !== "undefined" && logos.request)
            logos.request("basecamp.apps.launch", { app: "names_ui" }, function() {})
        if (namesMissing)
            installNote = "Opening Names Wallet… When it has loaded, press Try again. If nothing opens, it isn't installed."
    }

    // Asks Basecamp to open App Manager (needs "apps.install" in metadata.json). Names Wallet is listed
    // there only once the Names package repository is added, so the steps stay on screen.
    function openAppManager() {
        if (!(bridgeReady && logos.request)) {
            installNote = "Open App Manager in Basecamp. " + Logic.APP_MANAGER_LINE
            return
        }
        installNote = "Opening App Manager… " + Logic.APP_MANAGER_LINE
        logos.request("apps.install", { name: "names_ui" }, function(res) {
            var answer = Logic.intentAnswer(res)
            if (answer !== "ok")
                console.log("chunktech: apps.install names_ui:", JSON.stringify(res))
            var line = Logic.installAnswerLine(answer)
            if (line !== "")
                installNote = line
        })
        appManagerSettle.restart()
    }
    Timer { id: appManagerSettle; interval: 2500; onTriggered: if (root.installNote.indexOf("Opening App Manager… ") === 0) root.installNote = Logic.APP_MANAGER_LINE }

    function openNamesPage() {
        installNote = Qt.openUrlExternally(Logic.NAMES_PAGE)
            ? "Opened the Names Wallet download page in your browser. Install the module file, then the app file, then press Try again."
            : "Couldn't open a browser. The download page is " + Logic.NAMES_PAGE
    }

    function copyText(text, tag) {
        if (!text) return
        clipHelper.text = String(text)
        clipHelper.selectAll()
        clipHelper.copy()
        copiedTag = tag || "copied"
        copyClearTimer.restart()
    }

    function loadConfig() {
        configError = ""
        configChecking = true
        callCore("version", [], function(cv) {
            if (cv && typeof cv === "object")
                coreVersion = Logic.clean(cv.version || "")
        }, function() {}, 10000)
        callNames("get_config", [], function(cfg) {
            configChecking = false
            namesMissing = false
            namesNote = ""
            installNote = ""
            if (cfg && typeof cfg === "object") {
                moduleVersion = Logic.clean(cfg.module_version || "")
                callNames("capabilities", [], function(caps) {
                    walletInfo = Logic.walletCapabilities(cfg, caps)
                }, function() {
                    walletInfo = Logic.walletCapabilities(cfg, null)
                }, 15000)
            }
        }, function(err, busy, kind) {
            configChecking = false
            if (kind === "missing" || kind === "timeout") {
                namesMissing = true
                namesNote = Logic.namesNeededLine(kind)
            } else {
                configError = err
            }
        }, 15000)
        callNames("granted_accounts", [], function(g) {
            walletConnected = !!(g && g.connected === true)
        }, function() {}, 10000)
    }

    /// Calls `onReady` once ChunkTech has access in Names Wallet. When the person has to approve it
    /// there, ChunkTech waits and carries on by itself (never "press Store on LEZ again" when the
    /// button that matters is another); `button` names the one to press if access isn't given.
    function ensureConnected(onReady, onFail, button, where) {
        if (walletConnected) {
            onReady()
            return
        }
        callNames("granted_accounts", [], function(g) {
            if (g && g.connected === true) {
                walletConnected = true
                onReady()
            } else {
                callNames("request_access", ["Sign lez-chunk transactions for files you store in ChunkTech"], function(req) {
                    if (req && req.state === "approved") {
                        walletConnected = true
                        onReady()
                    } else {
                        accessWait = { request: String(req && req.request || ""), until: Date.now() + 10 * 60000, onReady: onReady, onFail: onFail, button: button || "Store on LEZ", where: where || "store" }
                        accessNote = "Approve access for ChunkTech in Names Wallet. ChunkTech carries on by itself once it's approved."
                        openNamesWallet()
                    }
                }, function(err) {
                    onFail(err)
                }, 15000)
            }
        }, function(err) {
            onFail(err)
        }, 15000)
    }

    function accessTick() {
        var w = accessWait
        if (w === null || accessBusy)
            return
        if (Date.now() > w.until) {
            accessWait = null
            accessNote = ""
            w.onFail("Access wasn't approved in 10 minutes, so nothing was sent. Press " + w.button + " to ask again.")
            return
        }
        accessBusy = true
        callNames("granted_accounts", [], function(g) {
            accessBusy = false
            if (accessWait !== w)
                return
            if (g && g.connected === true) {
                walletConnected = true
                accessWait = null
                accessNote = ""
                w.onReady()
                return
            }
            if (w.request === "")
                return
            callNames("request_status", [w.request], function(v) {
                if (accessWait !== w || !v)
                    return
                if (v.state === "rejected" || v.state === "cancelled" || v.state === "expired") {
                    accessWait = null
                    accessNote = ""
                    w.onFail("Access wasn't given, so nothing was sent. Press " + w.button + " to ask again.")
                }
            }, function() {}, 10000)
        }, function() {
            accessBusy = false
        }, 10000)
    }

    // ── File chooser ─────────────────────────────────────────────────────────────────

    function openFileDialog() {
        storeError = ""
        try {
            var dlg = Qt.createQmlObject(
                'import QtQuick.Dialogs; FileDialog { title: "Choose a file to store on LEZ" }',
                root,
                "chunkFileOpen"
            )
            dlg.accepted.connect(function() {
                var picked = Logic.dialogPath(dlg.selectedFile)
                if (picked !== "") {
                    folderMode = false
                    filePath = picked
                    storeError = ""
                }
                dlg.destroy()
            })
            dlg.rejected.connect(function() { dlg.destroy() })
            dlg.open()
        } catch (err) {
            storeError = "The system file picker isn't available here; paste the file's full path below."
        }
    }

    function openFolderDialog() {
        storeError = ""
        try {
            var dlg = Qt.createQmlObject(
                'import QtQuick.Dialogs; FolderDialog { title: "Choose a folder to publish on LEZ" }',
                root,
                "chunkFolderOpen"
            )
            dlg.accepted.connect(function() {
                var picked = Logic.dialogPath(dlg.selectedFolder)
                if (picked !== "") {
                    folderMode = true
                    filePath = picked
                    storeError = ""
                }
                dlg.destroy()
            })
            dlg.rejected.connect(function() { dlg.destroy() })
            dlg.open()
        } catch (err) {
            folderMode = true
            storeError = "The system folder picker isn't available here; paste the folder's full path below."
        }
    }

    // ── Step 1 actions (chunktech_core prepares calls -> Names Wallet signs via `calls`) ──

    function submitSetText(st) {
        if (!st || !st.name)
            return
        pointAsking = true
        // Approved with the store (Names 0.24.1): Names Wallet runs it at once, no access asked,
        // no second sheet. If it says otherwise (an older or another wallet), the two-step flow.
        if (followUpName !== "" && Logic.normalizeName(st.name) === followUpName) {
            followUpName = ""
            callNames("propose_set_text", [st.name, st.key, st.value, st.summary, st.options_json], function(pVal) {
                pointAsking = false
                pointRequestId = String(pVal.request || "")
                pointRequest = pVal
                console.log("chunktech: the name went with the store's approval: " + (pVal.follow_up === true) + ", " + pVal.state)
                if (pVal.state === "pending")
                    openNamesWallet()
            }, function(pErr) {
                if (/request_access|ask for access/i.test(String(pErr))) {
                    console.log("chunktech: the wallet didn't take the name with the store; asking for access")
                    submitSetText(st)
                    return
                }
                pointAsking = false
                pointError = pErr
            }, 30000)
            return
        }
        // Names 0.23.6 (independent review): set_text needs a connected app, as calls does.
        ensureConnected(function() {
            callNames("propose_set_text", [st.name, st.key, st.value, st.summary, st.options_json], function(pVal) {
                pointAsking = false
                pointRequestId = String(pVal.request || "")
                pointRequest = pVal
                openNamesWallet()
            }, function(pErr) {
                pointAsking = false
                pointError = pErr
                openNamesWallet()
            }, 30000)
        }, function(err) {
            pointAsking = false
            pointError = err
        }, "Point name at file", "point")
    }

    function startStore() {
        if (storeAsking || storeWaiting)
            return
        var pathProb = folderMode ? Logic.folderPathProblem(filePath) : Logic.filePathProblem(filePath)
        if (pathProb !== "") {
            storeError = pathProb
            return
        }
        var wantName = nameInput.trim() !== ""
        if (wantName) {
            var nameProb = Logic.nameProblem(nameInput)
            if (nameProb !== "") {
                pointError = nameProb
                return
            }
        }
        // The LNS name is set through Names Wallet; a folder is published through it too.
        if (namesMissing && (wantName || folderMode)) {
            storeError = folderMode ? "Publishing a folder needs Names Wallet for now. A single file can be stored through any LEZ wallet." : "Pointing an LNS name needs Names Wallet. Leave the name empty to store the file through any LEZ wallet."
            return
        }
        storeError = ""
        pointError = ""
        storeAsking = true
        var chosenPath = Logic.dialogPath(filePath)
        var chosenMime = showMimeField ? customMime.trim() : ""
        var cleanName = wantName ? Logic.normalizeName(nameInput) : ""
        var asFolder = folderMode
        var chunkProg = walletInfo.lezChunk || Logic.DEFAULT_CHUNK_PROGRAM

        var prepMethod = asFolder ? "prepare_folder" : "prepare_file"
        var prepArgs = asFolder ? [chosenPath, chunkProg] : [chosenPath, chosenMime, chunkProg]
        callCore(prepMethod, prepArgs, function(prep) {
            // A file that fits one request goes to whichever LEZ wallet the person uses; a bigger
            // one through Names Wallet when it is here, else as several requests (Jef, 2026-12-14).
            var plan = asFolder ? null : Logic.intentPlan(prep.calls_json, Logic.CALLS_PER_REQUEST)
            if (plan !== null && !plan.ok) {
                storeAsking = false
                storeError = plan.why
                return
            }
            if (plan !== null && (plan.fits || namesMissing) && bridgeReady && logos.request) {
                startIntentStore(prep, plan, chosenPath, wantName, cleanName)
                return
            }
            storeViaNames(prep, chosenPath, asFolder, wantName, cleanName)
        }, function(err) {
            storeAsking = false
            storeError = err
        }, 60000)
    }

    /// The store's state as it starts, the same for both ways of paying.
    function storeStarted(prep, chosenPath, asFolder, requestId, request) {
        storeAsking = false
        uploadId = String(prep.upload_id || "")
        storeRequestId = requestId
        storeRequest = Object.assign({}, prep, request, { kind: asFolder ? "store_folder" : "store_file" })
        clockNow = Date.now()
        storedAddress = ""
        storedFilename = Logic.clean(prep.folder_name || prep.filename || Logic.fileNameOf(chosenPath))
        storedSize = Number(prep.size || 0)
        storedPieces = Number(prep.pieces || 0)
        storedFeeSpent = ""
        pointedName = ""
        pointRequestId = ""
        pointRequest = null
        followUpName = ""
    }

    /// Binds the LNS name to the upload in ChunkTech Core: it is set once the CID is known.
    function bindName(cleanName, openWallet) {
        callCore("prepare_point_name", [cleanName, "pending:" + uploadId, "true"], function(pRes) {
            if (pRes && pRes.ready && pRes.set_text) {
                submitSetText(pRes.set_text)
            } else {
                pointRequest = { state: "running", phase: "waiting_upload", name: cleanName, progress: (pRes && pRes.progress) || "" }
                if (openWallet)
                    openNamesWallet()
            }
        }, function(pErr) {
            pointError = pErr
            if (openWallet)
                openNamesWallet()
        }, 15000)
    }

    function storeViaNames(prep, chosenPath, asFolder, wantName, cleanName) {
        // The name goes with the store's approval here too (Names 0.24.1); an older Names asks twice.
        var options = {}
        try { options = JSON.parse(prep.options_json || "{}") || {} } catch (e) { options = {} }
        if (wantName && walletInfo.followUps)
            options.then = Logic.followUpOf(cleanName)
        ensureConnected(function() {
            callNames("propose_calls", [prep.calls_json, prep.summary, JSON.stringify(options)], function(req) {
                storeStarted(prep, chosenPath, asFolder, String(req.request || ""), req)
                if (options.then)
                    followUpName = options.then.name
                callCore("attach_request", [uploadId, storeRequestId], function() {}, function() {}, 10000)
                if (wantName && uploadId !== "")
                    bindName(cleanName, true)
                else
                    openNamesWallet()
            }, function(err) {
                storeAsking = false
                storeError = err
            }, 60000)
        }, function(err) {
            storeAsking = false
            storeError = err
        }, asFolder ? "Publish folder on LEZ" : "Store on LEZ", "store")
    }

    // ── Paying through any LEZ wallet (`lez.transactions.send`) ───────────────────────

    function startIntentStore(prep, plan, chosenPath, wantName, cleanName) {
        storeStarted(prep, chosenPath, false, "intent:" + String(prep.upload_id || ""), { state: "running" })
        // The name goes with the store's approval when the wallet takes follow-ups (Names 0.24.1).
        var then = wantName && walletInfo.followUps ? Logic.followUpOf(cleanName) : null
        intentRun = { plan: plan, step: 0, txs: ({}), fee: "0", prep: prep, chosenPath: chosenPath, wantName: wantName, cleanName: cleanName, started: Date.now(),
            then: then, ref: "", asking: false, waiting: null, lastTick: 0 }
        if (wantName && uploadId !== "")
            bindName(cleanName, false)
        sendIntentStep()
    }

    function sendIntentStep() {
        var run = intentRun
        var steps = run.plan.requests.length
        // A fresh reference for each request: the wallet answers a repeat of it from its record.
        var ref = "chunktech-" + Qt.md5(String(run.prep.upload_id) + ":" + run.step + ":" + Date.now() + ":" + Math.random())
        var params
        try {
            // The name rides on every request of the store, a re-ask too, so a slow chain re-arms it.
            params = Logic.intentParams(run.plan, run.step, run.txs, ref, Logic.intentDescription(storedFilename, storedSize, run.step, steps), Logic.TESTNET_ZONE, run.then)
        } catch (e) {
            intentEnd(String(e.message || e))
            return
        }
        run.ref = ref
        run.asking = true
        run.calls = params.calls.length
        storeRequest = Object.assign({}, storeRequest, { state: "running", progress: Logic.intentWaitLine(run.step, steps, params.calls.length) })
        console.log("chunktech: asking a LEZ wallet for part " + (run.step + 1) + " of " + steps + " (" + params.calls.length + " calls, ref " + ref + (run.then ? ", with the name " + run.then.name : "") + ")")
        lastIntent = { params: params, answer: null, sent: Date.now(), answered: 0 }
        logos.request(Logic.SEND_INTENT, params, function(res) { intentAnswered(run, res) })
    }

    function intentAnswered(run, answer) {
        // Basecamp hands the answer over as Qt values: a list inside it isn't a JS Array
        // (Array.isArray is false), so a complete answer read as "only in part" (headless
        // matrix, 2026-12-14). Plain JSON first.
        var res = answer ? JSON.parse(JSON.stringify(answer)) : null
        if (lastIntent !== null)
            lastIntent = Object.assign({}, lastIntent, { answer: res, answered: Date.now() })
        if (intentRun !== run)
            return
        run.asking = false
        var steps = run.plan.requests.length
        if (!res || res.ok !== true) {
            var code = res && res.error ? String(res.error) : "failed"
            console.log("chunktech: the wallet answered " + code + " for part " + (run.step + 1) + " of " + steps)
            // A wallet that doesn't take the name with the store refuses the request as malformed
            // before showing it: asked again without it; the name then has its own approval.
            if (code === "bad_request" && run.then) {
                run.then = null
                sendIntentStep()
                return
            }
            // Basecamp gave up waiting, or the wallet answered "failed", while Names Wallet may still
            // be sending what the person approved: ChunkTech looks before it says anything failed.
            if ((code === "timeout" || code === "failed") && walletInfo.intentStatus && run.ref !== "") {
                intentLookBeforeEnd(run, code)
                return
            }
            // A Names Wallet older than 0.24 doesn't take the intent: it is asked directly.
            if (code === "unavailable" && run.step === 0 && !namesMissing) {
                intentRun = null
                callCore("forget_upload", [uploadId], function() {}, function() {}, 10000)
                storeRequestId = ""
                storeRequest = null
                storeAsking = true
                storeViaNames(run.prep, run.chosenPath, false, run.wantName, run.cleanName)
                return
            }
            if (code === "unavailable") {
                namesMissing = true
                namesNote = Logic.intentProblemLine("unavailable", false)
            }
            intentEnd(Logic.intentProblemLine(code, run.step > 0))
            return
        }
        if (run.then)
            followUpName = run.then.name
        var got = Logic.answeredTxs(run.plan, run.step, res.data)
        for (var index in got.txs)
            run.txs[index] = got.txs[index]
        run.fee = Logic.addDecimal(run.fee, got.fee)
        console.log("chunktech: part " + (run.step + 1) + " of " + steps + (got.complete ? " went through" : " went through only in part"))
        if (!got.complete) {
            var rows = Logic.intentRows(run.plan, run.step, res.data ? res.data.calls : null, false)
            intentWait(run, rows, false)
            return
        }
        intentStepDone(run)
    }

    /// Sent calls not in a block yet, or calls the wallet didn't send: wait for the sent ones (never
    /// ask for them again: "nonce 269 already pending"), then ask only for the rest. Red only for a
    /// call that failed on chain or was refused. `ended`: the wallet's request is known to be over.
    function intentWait(run, rows, ended) {
        for (var index in rows.txs)
            run.txs[index] = rows.txs[index]
        if (rows.failed.length > 0) {
            console.log("chunktech: a call failed: " + rows.failed[0].reason)
            var group = run.plan.requests[run.step]
            var anyIn = run.step > 0 || group.some(function(at) { return !!run.txs[at] || !!rows.sent[at] })
            intentEnd(anyIn ? Logic.intentProblemLine("incomplete", true) : Logic.intentProblemLine("failed", false))
            return
        }
        if (Object.keys(rows.sent).length === 0 && rows.left.length === 0) {
            intentStepDone(run)
            return
        }
        // An older wallet can't say where its calls stand: ChunkTech says so and sends nothing twice.
        if (!walletInfo.intentStatus && !walletInfo.txLanded) {
            intentHold(Logic.heldLine(true))
            return
        }
        run.waiting = { sent: rows.sent, left: rows.left, since: Date.now(), ended: ended || !walletInfo.intentStatus }
        run.lastTick = 0
        intentWaitShown(run)
    }

    function intentWaitShown(run) {
        var group = run.plan.requests[run.step]
        var inBlock = group.filter(function(index) { return !!run.txs[index] }).length
        var minutes = run.waiting ? Math.floor((Date.now() - run.waiting.since) / 60000) : 0
        storeRequest = Object.assign({}, storeRequest || {}, { state: "running", progress: Logic.waitBlockLine(inBlock, group.length, minutes) })
    }

    /// The wallet's answer said it failed or Basecamp timed out: if Names Wallet's request was
    /// approved and is sending, wait for it like any slow send; else it ends as before.
    function intentLookBeforeEnd(run, code) {
        callNames("intent_status", [run.ref], function(view) {
            if (intentRun !== run)
                return
            if (view && typeof view === "object" && view.state && view.state !== "pending" && view.state !== "rejected" && view.state !== "cancelled" && view.state !== "expired") {
                console.log("chunktech: the wallet's request is " + view.state + "; waiting for it")
                if (run.then)
                    followUpName = run.then.name
                var ended = Logic.intentEnded(view)
                var rows = Logic.intentRows(run.plan, run.step, view.items, true)
                // Still sending: nothing it hasn't sent is asked for until it ends.
                intentWait(run, ended ? rows : { txs: rows.txs, sent: rows.sent, left: rows.left, failed: rows.failed }, ended)
                return
            }
            intentEnd(Logic.intentProblemLine(code, run.step > 0))
        }, function() {
            if (intentRun === run)
                intentEnd(Logic.intentProblemLine(code, run.step > 0))
        }, 15000)
    }

    /// Every 8 s while a store goes through the intent: the wallet's view while it has the request
    /// (approved yet?), then the sent calls until they're in a block, then the rest.
    function intentTick() {
        var run = intentRun
        if (run === null || intentTickBusy || Date.now() - run.lastTick < 8000)
            return
        run.lastTick = Date.now()
        var steps = run.plan.requests.length
        if (run.asking) {
            if (!walletInfo.intentStatus || run.ref === "")
                return
            intentTickBusy = true
            callNames("intent_status", [run.ref], function(view) {
                intentTickBusy = false
                if (intentRun !== run || !run.asking || !view)
                    return
                storeRequest = Object.assign({}, storeRequest || {}, { state: "running", progress: Logic.intentStatusLine(view, run.step, steps, run.calls || 0) })
            }, function() {
                intentTickBusy = false
            }, 15000)
            return
        }
        var w = run.waiting
        if (w === null)
            return
        if (Date.now() - w.since > 30 * 60000) {
            intentHold(Logic.heldLine(false))
            return
        }
        // 1. Until the wallet's request is over, its own view says what was sent.
        if (!w.ended) {
            intentTickBusy = true
            callNames("intent_status", [run.ref], function(view) {
                intentTickBusy = false
                if (intentRun !== run || run.waiting !== w)
                    return
                if (!view || typeof view !== "object") {
                    w.ended = true
                    return
                }
                var rows = Logic.intentRows(run.plan, run.step, view.items, true)
                for (var index in rows.txs)
                    run.txs[index] = rows.txs[index]
                if (Logic.intentEnded(view)) {
                    if (rows.failed.length > 0) {
                        intentWait(run, rows, true)
                        return
                    }
                    w.sent = rows.sent
                    w.left = rows.left
                    w.ended = true
                }
                intentWaitShown(run)
            }, function() {
                intentTickBusy = false
            }, 15000)
            return
        }
        // 2. The sent calls, until each is in a block.
        var pending = Object.keys(w.sent)
        if (pending.length > 0) {
            if (!walletInfo.txLanded) {
                intentHold(Logic.heldLine(true))
                return
            }
            var at = pending[0]
            var hash = w.sent[at]
            intentTickBusy = true
            callNames("tx_landed", [hash], function(landed) {
                intentTickBusy = false
                if (intentRun !== run || run.waiting !== w || !landed)
                    return
                if (landed.state === "applied") {
                    run.txs[at] = hash
                    delete w.sent[at]
                    run.lastTick = 0
                } else if (landed.state === "reverted") {
                    console.log("chunktech: " + hash + " reverted")
                    intentEnd("A call was sent and failed on chain; its fee was charged. The pieces already in stay on LEZ; Store on LEZ starts the file again.")
                    return
                }
                intentWaitShown(run)
            }, function() {
                intentTickBusy = false
            }, 15000)
            return
        }
        // 3. All the sent ones are in: ask only for the rest, or carry on.
        run.waiting = null
        if (w.left.length > 0) {
            console.log("chunktech: asking again for " + w.left.length + " calls the wallet didn't send")
            run.plan = Logic.planWithLeft(run.plan, run.step, w.left)
            sendIntentStep()
            storeRequest = Object.assign({}, storeRequest || {}, { progress: Logic.askRestLine(w.left.length) })
            return
        }
        intentStepDone(run)
    }

    /// A request's calls are all in: the next request, or the CID.
    function intentStepDone(run) {
        var steps = run.plan.requests.length
        if (run.step + 1 < steps) {
            run.step++
            sendIntentStep()
            return
        }
        // Every call is in: ChunkTech Core works out the CID from the manifest's hash.
        callCore("update_upload", [uploadId, JSON.stringify(Logic.namesStatus(run.plan, run.txs, run.fee))], function(updated) {
            if (intentRun !== run)
                return
            intentRun = null
            storedPieces = Number(updated.pieces || storedPieces)
            storeRequest = Object.assign({}, storeRequest || {}, updated, { kind: "store_file", state: "done", progress: "", started: run.started, finished: Date.now(), total: storedPieces })
            storedAddress = Logic.clean(updated.cid || updated.address || "")
            storedFilename = Logic.clean(updated.filename || storedFilename)
            storedSize = Number(updated.size || storedSize)
            storedPieces = Number(updated.pieces || storedPieces)
            storedFeeSpent = Logic.clean(updated.fee_spent || run.fee || "")
            console.log("chunktech: stored as " + storedAddress)
            if (updated.ready_set_text)
                submitSetText(updated.ready_set_text)
        }, function(err) {
            intentEnd("Every piece is on LEZ, but ChunkTech Core couldn't work out the CID: " + err)
        }, 30000)
    }

    /// Ends a store sent through the intent with `line` shown, and tells ChunkTech Core.
    function intentEnd(line) {
        intentRun = null
        storeAsking = false
        storeRequest = Object.assign({}, storeRequest || {}, { state: "failed", error: line })
        if (uploadId !== "")
            callCore("update_upload", [uploadId, JSON.stringify({ state: "failed", error: line })], function() {}, function() {}, 10000)
        if (pointRequest !== null && pointRequest.phase === "waiting_upload")
            pointRequest = null
    }

    /// Ends a store sent through the intent without calling it a failure: some calls may still land,
    /// and nothing is sent twice. `line` says what to do.
    function intentHold(line) {
        intentRun = null
        storeAsking = false
        storeRequest = Object.assign({}, storeRequest || {}, { state: "held", error: line })
        if (uploadId !== "")
            callCore("update_upload", [uploadId, JSON.stringify({ state: "failed", error: line })], function() {}, function() {}, 10000)
        if (pointRequest !== null && pointRequest.phase === "waiting_upload")
            pointRequest = null
    }

    function cancelStore() {
        if (storeRequestId === "" || storeRequestId.indexOf("intent:") === 0)
            return
        var id = storeRequestId
        callNames("cancel_request", [id], function(value) {
            storeRequest = value
            storeRequestId = ""
        }, function(err) {
            storeError = err
        }, 15000)
    }

    function startOver() {
        intentRun = null
        followUpName = ""
        accessWait = null
        accessNote = ""
        filePath = ""
        customMime = ""
        uploadId = ""
        storeRequestId = ""
        storeRequest = null
        storeError = ""
        storedAddress = ""
        storedFilename = ""
        storedSize = 0
        storedPieces = 0
        storedFeeSpent = ""
        pasteMode = false
        pasteInput = ""
        pasteError = ""
        nameInput = ""
        pointRequestId = ""
        pointRequest = null
        pointError = ""
        pointedName = ""
    }

    function applyPastedAddress() {
        var parsed = Logic.parseChunkAddress(pasteInput)
        if (!parsed.ok) {
            pasteError = parsed.error
            return
        }
        pasteError = ""
        pasteMode = false
        storedAddress = parsed.cid
        storedFilename = ""
        storedSize = 0
        storedPieces = 0
        storedFeeSpent = ""
        pointedName = ""
        pointRequestId = ""
        pointRequest = null
        pointError = ""
    }

    // ── Step 2 actions (chunktech_core prepares set_text -> Names Wallet signs) ──────

    function startPointName() {
        if (pointAsking || pointWaiting)
            return
        var target = ""
        if (storedAddress !== "") {
            var addrCheck = Logic.parseChunkAddress(storedAddress)
            if (!addrCheck.ok) {
                pointError = addrCheck.error
                return
            }
            target = addrCheck.cid
        } else if (storeWaiting && uploadId !== "") {
            target = "pending:" + uploadId
        } else {
            pointError = "Choose a file and press Store on LEZ (or paste an existing address) first."
            return
        }
        var prob = Logic.nameProblem(nameInput)
        if (prob !== "") {
            pointError = prob
            return
        }
        pointError = ""
        pointAsking = true
        var cleanName = Logic.normalizeName(nameInput)
        callCore("prepare_point_name", [cleanName, target, "true"], function(pRes) {
            pointAsking = false
            if (pRes && pRes.ready && pRes.set_text) {
                submitSetText(pRes.set_text)
            } else {
                pointRequest = { state: "running", phase: "waiting_upload", name: cleanName, progress: (pRes && pRes.progress) || "" }
            }
        }, function(err) {
            pointAsking = false
            pointError = err
        }, 30000)
    }

    function cancelPoint() {
        if (pointRequestId === "")
            return
        var id = pointRequestId
        callNames("cancel_request", [id], function(value) {
            pointRequest = value
            pointRequestId = ""
        }, function(err) {
            pointError = err
        }, 15000)
    }

    // ── Status polling ───────────────────────────────────────────────────────────────

    function pollRequests() {
        clockNow = Date.now()
        if (intentRun !== null)
            intentTick()
        if (storeWaiting && !storePollBusy && storeRequestId.indexOf("intent:") !== 0) {
            storePollBusy = true
            var sid = storeRequestId
            var uid = uploadId
            callNames("request_status", [sid], function(value) {
                if (storeRequestId !== sid) {
                    storePollBusy = false
                    return
                }
                callCore("update_upload", [uid, JSON.stringify(value)], function(updated) {
                    storePollBusy = false
                    if (storeRequestId !== sid)
                        return
                    storeRequest = Object.assign({}, storeRequest || {}, updated, { kind: folderMode ? "store_folder" : "store_file" })
                    clockNow = Date.now()
                    if (updated && updated.next_batch) {
                        var nb = updated.next_batch
                        callNames("propose_calls", [nb.calls_json, nb.summary, nb.options_json || "{}"], function(nextReq) {
                            var nextId = String(nextReq.request || "")
                            storeRequestId = nextId
                            callCore("attach_request", [uid, nextId], function() {}, function() {}, 10000)
                            openNamesWallet()
                        }, function(err) {
                            storeError = err
                        }, 60000)
                    } else if (updated && updated.state === "done") {
                        storedAddress = Logic.clean(updated.cid || updated.address || "")
                        storedFilename = Logic.clean(updated.filename || storedFilename)
                        storedSize = Number(updated.size || storedSize)
                        storedPieces = Number(updated.pieces || storedPieces)
                        storedFeeSpent = Logic.clean(updated.fee_spent || "")
                        if (updated.ready_set_text)
                            submitSetText(updated.ready_set_text)
                    }
                }, function() {
                    storePollBusy = false
                    storeRequest = Object.assign({}, storeRequest || {}, value)
                }, 15000)
            }, function() {
                storePollBusy = false
            }, 15000)
        }
        if (pointWaiting && !pointPollBusy) {
            pointPollBusy = true
            var pid = pointRequestId
            callNames("request_status", [pid], function(value) {
                pointPollBusy = false
                if (pointRequestId !== pid)
                    return
                pointRequest = value
                if (value.state === "done") {
                    pointedName = Logic.normalizeName(value.name || nameInput)
                }
            }, function() {
                pointPollBusy = false
            }, 15000)
        }
    }

    Component.onCompleted: loadConfig()

    Timer {
        id: pollTimer
        interval: 2000
        repeat: true
        running: root.anyWaiting
        onTriggered: root.pollRequests()
    }

    Timer {
        id: accessTimer
        interval: 3000
        repeat: true
        running: root.accessWait !== null
        onTriggered: root.accessTick()
    }

    Timer {
        id: clockTimer
        interval: 1000
        repeat: true
        running: root.storeWaiting
        onTriggered: root.clockNow = Date.now()
    }

    Timer {
        id: copyClearTimer
        interval: 2500
        onTriggered: root.copiedTag = ""
    }

    TextEdit {
        id: clipHelper
        visible: false
    }

    // ── Local layout helpers ─────────────────────────────────────────────────────────

    component Card: Rectangle {
        default property alias content: inner.data
        Layout.fillWidth: true
        implicitHeight: inner.implicitHeight + 36
        radius: 8
        color: root.look.card
        border.width: 1
        border.color: root.look.line
        ColumnLayout {
            id: inner
            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 18 }
            spacing: 12
        }
    }

    component Heading: Text {
        textFormat: Text.PlainText
        Layout.fillWidth: true
        color: root.look.ink
        font.family: root.look.sans
        font.pixelSize: root.look.px(19)
        font.weight: Font.DemiBold
        wrapMode: Text.WordWrap
    }

    component Body: Text {
        textFormat: Text.PlainText
        Layout.fillWidth: true
        color: root.look.dim
        font.family: root.look.sans
        font.pixelSize: root.look.px(15)
        lineHeight: 1.3
        wrapMode: Text.Wrap
    }

    component StatusBanner: Rectangle {
        property string tone: "plain"   // "plain" | "waiting" | "good" | "problem"
        property string text: ""
        visible: text !== ""
        Layout.fillWidth: true
        implicitHeight: bannerText.implicitHeight + 20
        radius: 6
        color: root.look.raised
        border.width: 1
        border.color: tone === "problem" ? root.look.alarm : tone === "good" ? root.look.good : tone === "waiting" ? root.look.brass : root.look.line
        Text {
            id: bannerText
            textFormat: Text.PlainText
            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 10 }
            text: parent.text
            color: parent.tone === "problem" ? root.look.alarm : parent.tone === "good" ? root.look.good : root.look.ink
            font.family: root.look.sans
            font.pixelSize: root.look.px(15)
            font.weight: parent.tone === "good" || parent.tone === "problem" ? Font.DemiBold : Font.Medium
            wrapMode: Text.Wrap
        }
    }

    // ── Screen ───────────────────────────────────────────────────────────────────────

    Rectangle { anchors.fill: parent; color: look.slate }

    Flickable {
        id: page
        anchors.fill: parent
        contentHeight: column.implicitHeight + 80
        clip: true
        boundsBehavior: Flickable.StopAtBounds

        ColumnLayout {
            id: column
            x: root.width >= 600 ? look.edge : 24
            y: 40
            width: Math.min(root.width - 2 * x, look.pageWidth)
            spacing: 16

            PageHeader {
                look: root.look
                title: "ChunkTech"
                sentence: "Store a file permanently on LEZ via lez-chunk and point an LNS name at its CID. Your LEZ wallet signs every step."
                runsOnPrefix: "Runs on"
                network: "LEZ testnet (0.4)"
                networkDetail: root.walletInfo.host
            }

            StatusBanner {
                tone: "problem"
                text: root.namesMissing ? "" : (root.configError !== "" ? root.configError : root.walletInfo.warning)
            }

            // ── Names Wallet needed: it signs every step, so nothing works without it ─────────
            Card {
                visible: root.namesMissing
                Heading { text: "Names Wallet not found" }
                Body { text: root.namesNote }
                Body { text: "A single file can still be stored through any LEZ wallet installed in Basecamp: press Store on LEZ and Basecamp asks it. Folders and LNS names need Names Wallet." }
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 10
                    Action {
                        look: root.look
                        label: "Get Names Wallet"
                        strong: true
                        onPressed: root.openNamesPage()
                    }
                    Action {
                        look: root.look
                        label: "Open App Manager"
                        onPressed: root.openAppManager()
                    }
                    Action {
                        look: root.look
                        label: root.configChecking ? "Checking…" : "Try again"
                        enabledNow: !root.configChecking
                        onPressed: root.loadConfig()
                    }
                }
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 18
                    Link {
                        look: root.look
                        text: root.copiedTag === "repo" ? "Copied" : "Copy repository address"
                        onPressed: root.copyText(Logic.NAMES_REPO, "repo")
                    }
                    Link {
                        look: root.look
                        text: "Already installed? Open Names Wallet"
                        onPressed: root.openNamesWallet()
                    }
                }
                Body {
                    visible: root.installNote !== ""
                    text: root.installNote
                }
            }

            // ── Step 1: Pick a file and store it on LEZ ──────────────────────────────
            Card {
                Heading { text: root.folderMode ? "1. Publish a folder on LEZ" : "1. Store a file on LEZ" }
                Body { text: root.folderMode
                    ? "Choose a folder: a whole site, up to " + Logic.MAX_FOLDER_FILES + " files and " + Logic.formatBytes(Logic.MAX_FOLDER_BYTES) + " in all, each file up to " + Logic.formatBytes(Logic.MAX_FILE_BYTES) + ". Names Wallet stores every file, then one folder list per folder, and gives you one address for the whole site. Put an index.html at the top for its front page."
                    : "Choose any file up to " + Logic.formatBytes(Logic.MAX_FILE_BYTES) + ", or a whole folder. Your LEZ wallet shows what will be sent and the fee, and stores it once you approve. A file up to about 1.3 MiB takes one approval; a bigger one takes one approval in Names Wallet, or several in another wallet." }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 10
                    Action {
                        look: root.look
                        label: "Choose a file"
                        enabledNow: !root.storeAsking && !root.storeWaiting
                        onPressed: root.openFileDialog()
                    }
                    Action {
                        look: root.look
                        label: "Choose a folder"
                        enabledNow: !root.storeAsking && !root.storeWaiting
                        onPressed: root.openFolderDialog()
                    }
                    Link {
                        look: root.look
                        visible: !root.storeWaiting && root.storedAddress === ""
                        text: root.pasteMode ? "Store a new file instead" : "Have an address already?"
                        onPressed: {
                            root.pasteMode = !root.pasteMode
                            root.pasteError = ""
                        }
                    }
                }

                // Manual path field (also displays the path chosen from the file picker)
                Field {
                    visible: !root.pasteMode
                    Layout.fillWidth: true
                    look: root.look
                    code: true
                    size: root.look.px(15)
                    hint: root.folderMode ? "/path/to/your/site-folder" : "/path/to/your/file.png"
                    text: root.filePath
                    onTextChanged: if (text !== root.filePath) { root.filePath = text; root.storeError = "" }
                    onAccepted: root.startStore()
                }

                Body {
                    visible: !root.pasteMode && root.filePath !== "" && root.fileProblem === ""
                    color: root.look.ink
                    text: (root.folderMode ? "Folder: " : "Selected: ") + Logic.fileNameOf(root.filePath)
                }

                StatusBanner {
                    visible: !root.pasteMode && root.fileProblem !== ""
                    tone: "problem"
                    text: root.fileProblem
                }

                Link {
                    visible: !root.pasteMode && !root.storeWaiting && !root.folderMode
                    look: root.look
                    text: root.showMimeField ? "Hide MIME type" : "Override MIME type (optional)"
                    onPressed: root.showMimeField = !root.showMimeField
                }

                Field {
                    visible: !root.pasteMode && root.showMimeField && !root.folderMode
                    Layout.fillWidth: true
                    look: root.look
                    code: true
                    size: root.look.px(15)
                    hint: "auto-detected from filename (e.g. image/png)"
                    text: root.customMime
                    onTextChanged: if (text !== root.customMime) root.customMime = text
                }

                // Paste an existing CID, lezchunk:<hex>, or bare 64-hex address directly
                ColumnLayout {
                    visible: root.pasteMode
                    Layout.fillWidth: true
                    spacing: 10
                    Field {
                        Layout.fillWidth: true
                        look: root.look
                        code: true
                        size: root.look.px(15)
                        hint: "zz3MgqSM51… or lezchunk:<64 hex> or 64 hex"
                        text: root.pasteInput
                        onTextChanged: if (text !== root.pasteInput) { root.pasteInput = text; root.pasteError = "" }
                        onAccepted: root.applyPastedAddress()
                    }
                    StatusBanner { tone: "problem"; text: root.pasteError }
                    Action {
                        look: root.look
                        strong: true
                        label: "Use this file CID"
                        enabledNow: root.pasteInput.trim() !== ""
                        onPressed: root.applyPastedAddress()
                    }
                }

                Body {
                    visible: !root.pasteMode && !root.storeWaiting && root.storedAddress === "" && root.nameInput.trim() !== "" && root.nameValidation === ""
                    color: root.look.ink
                    text: "Pressing Store on LEZ will also start registering/pointing " + Logic.normalizeName(root.nameInput) + ".lez in parallel."
                }

                RowLayout {
                    visible: !root.pasteMode
                    Layout.fillWidth: true
                    spacing: 12
                    Action {
                        look: root.look
                        strong: true
                        label: root.folderMode ? "Publish folder on LEZ" : "Store on LEZ"
                        busyLabel: "Preparing…"
                        working: root.storeAsking
                        enabledNow: !root.storeWaiting && !(root.namesMissing && root.folderMode) && !root.walletInfo.outdated && root.filePath.trim() !== "" && root.fileProblem === "" && (root.nameInput.trim() === "" || root.nameValidation === "")
                        onPressed: root.startStore()
                    }
                    Action {
                        visible: root.storeRequest !== null && root.storeRequest.state === "pending"
                        look: root.look
                        label: "Open Names Wallet"
                        onPressed: root.openNamesWallet()
                    }
                    Link {
                        visible: root.storeRequest !== null && root.storeRequest.state === "pending"
                        look: root.look
                        text: "Cancel"
                        onPressed: root.cancelStore()
                    }
                }

                // The folder's plan, as Names Wallet read it (files, size, pieces, time, fee)
                Body {
                    visible: root.folderMode && root.storeRequest !== null && root.storeRequest.kind === "store_folder"
                    color: root.look.ink
                    text: visible ? Logic.folderPlanLine(root.storeRequest) + " · " + Logic.folderTimeLine(root.storeRequest) + (root.storeRequest.fee_note ? " · " + Logic.clean(root.storeRequest.fee_note) : "") : ""
                }

                StatusBanner {
                    tone: root.storeRequest === null ? "plain"
                        : root.storeRequest.state === "done" ? "good"
                        : root.storeRequest.state === "failed" || root.storeRequest.state === "rejected" || root.storeRequest.state === "expired" ? "problem"
                        : "waiting"
                    text: root.storeRequest !== null ? Logic.storeProgressLine(root.storeRequest, root.clockNow) : ""
                }

                StatusBanner {
                    tone: "problem"
                    text: root.storeError
                }

                StatusBanner {
                    tone: "waiting"
                    text: root.accessWait !== null && root.accessWait.where === "store" ? root.accessNote : ""
                }
            }

            // ── Stored CID card ──────────────────────────────────────────────────────
            Card {
                visible: root.storedAddress !== ""
                Heading { text: "Your file on LEZ (CID)" }

                Rectangle {
                    Layout.fillWidth: true
                    implicitHeight: addrText.implicitHeight + 20
                    radius: 6
                    color: root.look.slate
                    border.width: 1
                    border.color: root.look.line
                    Text {
                        id: addrText
                        textFormat: Text.PlainText
                        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 10 }
                        text: root.storedAddress
                        color: root.look.ink
                        font.family: root.look.mono
                        font.pixelSize: root.look.px(14)
                        wrapMode: Text.WrapAnywhere
                    }
                }

                FactRow {
                    visible: root.storedFilename !== ""
                    look: root.look
                    key: root.folderMode ? "Folder" : "File"
                    value: root.folderMode
                        ? Logic.folderSummaryLine(root.storedFilename, root.storeRequest ? Number(root.storeRequest.file_count || 0) : 0, root.storedSize, root.storedPieces)
                        : Logic.fileSummaryLine(root.storedFilename, root.storedSize, root.storedPieces, root.storeRequest)
                }

                FactRow {
                    visible: root.storedFeeSpent !== ""
                    look: root.look
                    key: "Fee spent"
                    value: Logic.grouped(root.storedFeeSpent) + " LEZ"
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 12
                    Action {
                        look: root.look
                        label: root.copiedTag === "cid" ? "Copied" : "Copy CID"
                        onPressed: root.copyText(root.storedAddress, "cid")
                    }
                    Link {
                        look: root.look
                        text: "Store another file"
                        onPressed: root.startOver()
                    }
                }
            }

            // ── Step 2: Register a name for it? (available before, during, or after upload) ──
            Card {
                Heading { text: "Register a name for it?" }
                Body { text: "Optional: type an LNS name before, during, or after the upload so anyone can open your file in the LNS Browser. If the name is free, Names Wallet registers it for 1 year while the file uploads and sets its cid record once done." }

                Field {
                    Layout.fillWidth: true
                    look: root.look
                    size: root.look.px(16)
                    hint: "mycat (without .lez)"
                    text: root.nameInput
                    onTextChanged: if (text !== root.nameInput) { root.nameInput = text; root.pointError = "" }
                    onAccepted: {
                        if (root.storedAddress !== "" || root.storeWaiting)
                            root.startPointName()
                        else if (root.filePath.trim() !== "" && root.fileProblem === "")
                            root.startStore()
                    }
                }

                Body {
                    visible: root.nameInput.trim() !== "" && root.nameValidation === ""
                    text: "Will open at " + Logic.lnsUrl(root.nameInput) + " in the LNS Browser."
                }

                StatusBanner {
                    visible: root.nameValidation !== ""
                    tone: "problem"
                    text: root.nameValidation
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 12
                    Action {
                        look: root.look
                        strong: true
                        label: root.storeWaiting && root.storedAddress === "" ? "Register & point while uploading" : "Point name at file"
                        busyLabel: "Checking name…"
                        working: root.pointAsking
                        enabledNow: !root.namesMissing && !root.pointWaiting && !root.walletInfo.outdated && root.nameInput.trim() !== "" && root.nameValidation === "" && (root.storedAddress !== "" || root.storeWaiting)
                        onPressed: root.startPointName()
                    }
                    Action {
                        visible: root.pointRequest !== null && root.pointRequest.state === "pending"
                        look: root.look
                        label: "Open Names Wallet"
                        onPressed: root.openNamesWallet()
                    }
                    Link {
                        visible: root.pointRequest !== null && root.pointRequest.state === "pending"
                        look: root.look
                        text: "Cancel"
                        onPressed: root.cancelPoint()
                    }
                }

                StatusBanner {
                    tone: root.pointRequest === null ? "plain"
                        : root.pointRequest.state === "done" ? "good"
                        : root.pointRequest.state === "failed" || root.pointRequest.state === "rejected" || root.pointRequest.state === "expired" ? "problem"
                        : "waiting"
                    text: root.pointRequest !== null ? Logic.pointProgressLine(root.pointRequest, root.folderMode) : ""
                }

                StatusBanner {
                    tone: "waiting"
                    text: root.accessWait !== null && root.accessWait.where === "point" ? root.accessNote : ""
                }

                StatusBanner {
                    tone: "problem"
                    text: root.pointError
                }

                RowLayout {
                    visible: root.pointedName !== ""
                    Layout.fillWidth: true
                    spacing: 12
                    Action {
                        look: root.look
                        label: root.copiedTag === "lns" ? "Copied" : "Copy " + Logic.lnsUrl(root.pointedName)
                        onPressed: root.copyText(Logic.lnsUrl(root.pointedName), "lns")
                    }
                }
            }

            // ── Technical details (collapsed) ────────────────────────────────────────
            TechDetails {
                look: root.look
                title: "Technical details"
                summary: root.walletInfo.lezChunk !== "" ? "lez-chunk · Names " + root.moduleVersion : "Names Wallet Provider SDK"
                FactRow { look: root.look; key: "lez-chunk program"; monospace: true; value: root.walletInfo.lezChunk || "Not configured on this network" }
                FactRow { look: root.look; key: "Names module"; value: root.moduleVersion !== "" ? root.moduleVersion : "Connecting…" }
                FactRow { look: root.look; key: "Piece size"; value: "64 KiB (up to " + Logic.formatBytes(Logic.MAX_FILE_BYTES) + " per file, up to 15 in flight)" }
                FactRow { look: root.look; key: "Text record key"; monospace: true; value: "cid" }
            }
        }
    }
}
