// ChunkTech: store a file or folder permanently on LEZ via lez-chunk and point an LNS name at it.
//
// Chunking, zstd compression, lez-chunk v2 instructions, # lns-links/1 folder lists, and pending
// state live in ChunkTech's own `chunktech_core` module. Names Wallet signs generic `calls` and
// `set_text` requests (WALLET-API.md v1). ChunkTech never sees a wallet key.
//
// When Names Wallet is missing and Basecamp's own LEZ Wallet (lez_core 0.8.0 or later) answers,
// ChunkTech can pay through it: chunktech_core makes every lez_core call (no numbers cross from
// QML), ChunkTech shows the account and the fee from a dry run, and nothing is sent before
// Approve. Pointing an LNS name still needs Names Wallet.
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

    // ── LEZ Wallet path (Names Wallet missing; chunktech_core pays through lez_core) ──
    property var lezStatus: null
    property bool lezChecking: false
    property string lezAccount: ""
    property var lezQuote: null
    property bool lezQuoting: false
    property bool lezStarting: false
    property string lezError: ""
    property var lezUpload: null
    property bool lezStepBusy: false
    property bool lezFaucetBusy: false
    property string lezFaucetNote: ""
    property string lezNote: ""
    readonly property bool lezPath: Logic.lezUsable(namesMissing, lezStatus)
    readonly property bool lezSending: Logic.lezStepping(lezUpload)
    readonly property bool lezApproving: lezQuote !== null && lezUpload !== null && !!lezUpload.lez && lezUpload.lez.approved !== true && lezUpload.state !== "done"
    readonly property bool lezBusy: lezQuoting || lezStarting || lezSending || lezApproving || (lezUpload !== null && lezUpload.state === "stuck")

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
                loadLez()
            } else {
                configError = err
            }
        }, 15000)
        callNames("granted_accounts", [], function(g) {
            walletConnected = !!(g && g.connected === true)
        }, function() {}, 10000)
    }

    function ensureConnected(onReady, onFail) {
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
                        openNamesWallet()
                        onFail("Approve account access in Names Wallet first, then press Store on LEZ again.")
                    }
                }, function(err) {
                    onFail(err)
                }, 15000)
            }
        }, function(err) {
            onFail(err)
        }, 15000)
    }

    // ── LEZ Wallet path ──────────────────────────────────────────────────────────────

    function openLezWallet() {
        if (bridgeReady && logos.request)
            logos.request("basecamp.apps.launch", { app: Logic.LEZ_WALLET_APP }, function() {})
        lezNote = "Opening LEZ Wallet… Unlock it there, then press Try again here. If nothing opens, install LEZ Wallet from App Manager."
    }

    // Whether LEZ Wallet is there and unlocked, and its public accounts (chunktech_core reads them).
    function loadLez() {
        if (lezChecking)
            return
        lezChecking = true
        callCore("lez_status", [], function(st) {
            lezChecking = false
            lezStatus = st
            lezAccount = Logic.lezPickAccount(st ? st.accounts : [], lezAccount)
            if (st && st.state === "ready")
                lezNote = ""
            resumeLez()
        }, function(err) {
            lezChecking = false
            lezStatus = { state: "missing", line: Logic.clean(err), accounts: [] }
        }, 60000)
    }

    // A LEZ Wallet upload that was sending when ChunkTech closed carries on (or shows why it stopped).
    function resumeLez() {
        if (lezUpload !== null || uploadId !== "")
            return
        callCore("list_pending", [], function(list) {
            var u = Logic.lezResumable(list)
            if (!u || lezUpload !== null || uploadId !== "")
                return
            uploadId = String(u.upload_id || "")
            folderMode = u.kind === "folder"
            storedFilename = Logic.clean(u.filename || "")
            storedSize = Number(u.size || 0)
            storedPieces = Number(u.pieces || 0)
            lezAccount = Logic.clean(u.lez.account || lezAccount)
            lezUpload = u
        }, function() {}, 15000)
    }

    // Prepare the file (or folder) and check the fee with dry runs. Nothing is sent.
    function startLezStore() {
        if (lezBusy || storeAsking)
            return
        var pathProb = folderMode ? Logic.folderPathProblem(filePath) : Logic.filePathProblem(filePath)
        if (pathProb !== "") {
            storeError = pathProb
            return
        }
        if (lezAccount === "") {
            lezError = "Choose the LEZ Wallet account that pays first."
            return
        }
        storeError = ""
        lezError = ""
        lezQuoting = true
        var chosenPath = Logic.dialogPath(filePath)
        var chosenMime = showMimeField ? customMime.trim() : ""
        var asFolder = folderMode
        var chunkProg = Logic.DEFAULT_CHUNK_PROGRAM
        var prepMethod = asFolder ? "lez_prepare_folder" : "lez_prepare_file"
        var prepArgs = asFolder ? [chosenPath, chunkProg] : [chosenPath, chosenMime, chunkProg]
        callCore(prepMethod, prepArgs, function(prep) {
            uploadId = String(prep.upload_id || "")
            storedAddress = ""
            storedFilename = Logic.clean(prep.folder_name || prep.filename || Logic.fileNameOf(chosenPath))
            storedSize = Number(prep.size || 0)
            storedPieces = Number(prep.pieces || 0)
            storedFeeSpent = ""
            storeRequest = Object.assign({}, prep, { kind: asFolder ? "store_folder" : "store_file", state: "prepared" })
            quoteLez()
        }, function(err) {
            lezQuoting = false
            storeError = err
        }, 120000)
    }

    // The fee check for the prepared upload and the chosen account (two dry runs in LEZ Wallet).
    function quoteLez() {
        lezQuoting = true
        lezError = ""
        callCore("lez_quote", [uploadId, lezAccount], function(view) {
            lezQuoting = false
            lezUpload = view
            lezQuote = view.quote || null
        }, function(err) {
            lezQuoting = false
            lezError = err
        }, 300000)
    }

    // The approval: ChunkTech starts sending, one transaction at a time.
    function approveLez() {
        if (lezStarting || uploadId === "")
            return
        lezStarting = true
        lezError = ""
        callCore("lez_start", [uploadId, lezAccount], function(view) {
            lezStarting = false
            lezQuote = null
            lezUpload = view
            stepLez()
        }, function(err) {
            lezStarting = false
            lezError = err
        }, 60000)
    }

    function cancelLezQuote() {
        var id = uploadId
        lezQuote = null
        lezUpload = null
        uploadId = ""
        storeRequest = null
        if (id !== "")
            callCore("forget_upload", [id], function() {}, function() {}, 15000)
    }

    function stopLez() {
        if (uploadId === "")
            return
        callCore("lez_stop", [uploadId], function(view) {
            lezUpload = view
        }, function(err) {
            lezError = err
        }, 30000)
    }

    // One step: at most one send or one status poll, made by chunktech_core.
    function stepLez() {
        if (lezStepBusy || uploadId === "")
            return
        lezStepBusy = true
        var id = uploadId
        callCore("lez_step", [id], function(view) {
            lezStepBusy = false
            if (uploadId !== id)
                return
            lezUpload = view
            clockNow = Date.now()
            if (view && view.state === "done") {
                storedAddress = Logic.clean(view.cid || view.address || "")
                storedFilename = Logic.clean(view.filename || storedFilename)
                storedSize = Number(view.size || storedSize)
                storedPieces = Number(view.pieces || storedPieces)
                if (view.ready_set_text)
                    pointError = Logic.LEZ_NAME_NEEDS_NAMES
            }
        }, function(err) {
            lezStepBusy = false
            lezError = err
        }, 200000)
    }

    // Test LEZ for the chosen account, from the faucet Names Wallet uses (asked by chunktech_core).
    function askFaucet() {
        if (lezAccount === "")
            return
        lezFaucetBusy = true
        if (lezFaucetNote === "")
            lezFaucetNote = "Asking the faucet…"
        var acct = lezAccount
        callCore("lez_faucet", [acct], function(answer) {
            if (answer && answer.code === "pending") {
                lezFaucetNote = Logic.lezFaucetLine(answer)
                faucetTimer.restart()
                return
            }
            lezFaucetBusy = false
            lezFaucetNote = Logic.lezFaucetLine(answer)
            if (answer && answer.ok === true)
                loadLez()
        }, function(err) {
            lezFaucetBusy = false
            lezFaucetNote = err
        }, 60000)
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
        })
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
        storeError = ""
        pointError = ""
        storeAsking = true
        var chosenPath = Logic.dialogPath(filePath)
        var chosenMime = showMimeField ? customMime.trim() : ""
        var cleanName = wantName ? Logic.normalizeName(nameInput) : ""
        var asFolder = folderMode
        var chunkProg = walletInfo.lezChunk || Logic.DEFAULT_CHUNK_PROGRAM

        ensureConnected(function() {
            var prepMethod = asFolder ? "prepare_folder" : "prepare_file"
            var prepArgs = asFolder ? [chosenPath, chunkProg] : [chosenPath, chosenMime, chunkProg]
            callCore(prepMethod, prepArgs, function(prep) {
                callNames("propose_calls", [prep.calls_json, prep.summary, prep.options_json || "{}"], function(req) {
                    storeAsking = false
                    var reqId = String(req.request || "")
                    uploadId = String(prep.upload_id || "")
                    storeRequestId = reqId
                    storeRequest = Object.assign({}, prep, req, { kind: asFolder ? "store_folder" : "store_file" })
                    clockNow = Date.now()
                    storedAddress = ""
                    storedFilename = Logic.clean(prep.folder_name || prep.filename || Logic.fileNameOf(chosenPath))
                    storedSize = Number(prep.size || 0)
                    storedPieces = Number(prep.pieces || 0)
                    storedFeeSpent = ""
                    pointedName = ""
                    pointRequestId = ""
                    pointRequest = null
                    callCore("attach_request", [uploadId, reqId], function() {}, function() {}, 10000)
                    if (wantName && uploadId !== "") {
                        callCore("prepare_point_name", [cleanName, "pending:" + uploadId, "true"], function(pRes) {
                            if (pRes && pRes.ready && pRes.set_text) {
                                submitSetText(pRes.set_text)
                            } else {
                                pointRequest = { state: "running", phase: "waiting_upload", name: cleanName, progress: (pRes && pRes.progress) || "" }
                                openNamesWallet()
                            }
                        }, function(pErr) {
                            pointError = pErr
                            openNamesWallet()
                        }, 15000)
                    } else {
                        openNamesWallet()
                    }
                }, function(err) {
                    storeAsking = false
                    storeError = err
                }, 60000)
            }, function(err) {
                storeAsking = false
                storeError = err
            }, 60000)
        }, function(err) {
            storeAsking = false
            storeError = err
        })
    }

    function cancelStore() {
        if (storeRequestId === "")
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
        lezQuote = null
        lezUpload = null
        lezError = ""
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
        if (storeWaiting && !storePollBusy) {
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
        id: clockTimer
        interval: 1000
        repeat: true
        running: root.storeWaiting
        onTriggered: root.clockNow = Date.now()
    }

    Timer {
        id: lezTimer
        interval: 4000
        repeat: true
        running: root.lezSending && !root.lezStepBusy
        onTriggered: root.stepLez()
    }

    Timer {
        id: faucetTimer
        interval: 3000
        onTriggered: if (root.lezFaucetBusy) root.askFaucet()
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
                sentence: root.lezPath
                    ? "Store a file permanently on LEZ via lez-chunk. LEZ Wallet pays for each step once you approve here."
                    : "Store a file permanently on LEZ via lez-chunk and point an LNS name at its CID. Names Wallet signs every step."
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
                Heading { text: root.lezPath ? "Names Wallet (optional)" : "Names Wallet needed" }
                Body { text: root.lezPath ? "ChunkTech is paying with LEZ Wallet below. Install Names Wallet to also point an LNS name at your files." : root.namesNote }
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

            // ── Pay with LEZ Wallet: Names Wallet missing, Basecamp's own LEZ Wallet pays ──────
            Card {
                visible: root.namesMissing
                Heading { text: "Pay with LEZ Wallet" }
                Body { text: Logic.LEZ_WALLET_NOTE }
                Body {
                    color: root.lezPath ? root.look.dim : root.look.ink
                    text: root.lezChecking && root.lezStatus === null ? "Checking LEZ Wallet…" : Logic.lezStatusLine(root.lezStatus)
                }

                // The account that pays (public accounts of the unlocked LEZ Wallet)
                Repeater {
                    model: root.lezPath ? root.lezStatus.accounts : []
                    delegate: Action {
                        required property var modelData
                        look: root.look
                        label: (modelData.account === root.lezAccount ? "● " : "○ ") + Logic.lezAccountLine(modelData)
                        strong: modelData.account === root.lezAccount
                        enabledNow: !root.lezBusy
                        onPressed: { root.lezAccount = modelData.account; root.lezFaucetNote = ""; root.lezError = "" }
                    }
                }
                Body {
                    visible: root.lezPath && Number(root.lezStatus.more_accounts || 0) > 0
                    text: "Showing the first " + (root.lezPath ? root.lezStatus.accounts.length : 0) + " public accounts."
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 10
                    Action {
                        visible: root.lezPath
                        look: root.look
                        label: "Get test LEZ"
                        busyLabel: "Asking the faucet…"
                        working: root.lezFaucetBusy
                        enabledNow: root.lezAccount !== ""
                        onPressed: root.askFaucet()
                    }
                    Action {
                        look: root.look
                        label: "Open LEZ Wallet"
                        onPressed: root.openLezWallet()
                    }
                    Action {
                        look: root.look
                        label: root.lezChecking ? "Checking…" : "Try again"
                        enabledNow: !root.lezChecking
                        onPressed: root.loadLez()
                    }
                }
                Body {
                    visible: root.lezFaucetNote !== ""
                    color: root.look.ink
                    text: root.lezFaucetNote
                }
                Body {
                    visible: root.lezNote !== ""
                    text: root.lezNote
                }
            }

            // ── Step 1: Pick a file and store it on LEZ ──────────────────────────────
            Card {
                Heading { text: root.folderMode ? "1. Publish a folder on LEZ" : "1. Store a file on LEZ" }
                Body { text: root.folderMode
                    ? "Choose a folder: a whole site, up to " + Logic.MAX_FOLDER_FILES + " files and " + Logic.formatBytes(Logic.MAX_FOLDER_BYTES) + " in all, each file up to " + Logic.formatBytes(Logic.MAX_FILE_BYTES) + ". Names Wallet stores every file, then one folder list per folder, and gives you one address for the whole site. Put an index.html at the top for its front page."
                    : root.lezPath
                        ? "Choose any file up to " + Logic.formatBytes(Logic.MAX_FILE_BYTES) + ", or a whole folder. ChunkTech reads it, checks the fee with LEZ Wallet, and once you approve sends its pieces one at a time, each waited for in a block (this testnet can take minutes per piece)."
                        : "Choose any file up to " + Logic.formatBytes(Logic.MAX_FILE_BYTES) + ", or a whole folder. Names Wallet reads it, shows the piece count, time estimate and approximate LEZ fee, and stores up to 15 pieces at a time once you approve." }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 10
                    Action {
                        look: root.look
                        label: "Choose a file"
                        enabledNow: !root.storeAsking && !root.storeWaiting && !root.lezBusy
                        onPressed: root.openFileDialog()
                    }
                    Action {
                        look: root.look
                        label: "Choose a folder"
                        enabledNow: !root.storeAsking && !root.storeWaiting && !root.lezBusy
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
                        visible: !root.lezPath
                        look: root.look
                        strong: true
                        label: root.folderMode ? "Publish folder on LEZ" : "Store on LEZ"
                        busyLabel: "Asking Names Wallet…"
                        working: root.storeAsking
                        enabledNow: !root.namesMissing && !root.storeWaiting && !root.walletInfo.outdated && root.filePath.trim() !== "" && root.fileProblem === "" && (root.nameInput.trim() === "" || root.nameValidation === "")
                        onPressed: root.startStore()
                    }
                    Action {
                        visible: root.lezPath
                        look: root.look
                        strong: true
                        label: root.folderMode ? "Check the fee to publish" : "Check the fee"
                        busyLabel: "Checking the fee…"
                        working: root.lezQuoting
                        enabledNow: !root.lezBusy && root.lezAccount !== "" && root.filePath.trim() !== "" && root.fileProblem === ""
                        onPressed: root.startLezStore()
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

                // ChunkTech's approval for the LEZ Wallet path: nothing is sent before Approve.
                Rectangle {
                    visible: root.lezApproving
                    Layout.fillWidth: true
                    implicitHeight: approveCol.implicitHeight + 28
                    radius: 6
                    color: root.look.raised
                    border.width: 1
                    border.color: root.look.brass
                    ColumnLayout {
                        id: approveCol
                        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
                        spacing: 10
                        Heading { text: "Approve this upload?" }
                        Body { text: "Nothing has been sent yet. When you approve, LEZ Wallet signs and pays for each transaction below; ChunkTech sends them one at a time." }
                        Repeater {
                            model: Logic.lezQuoteLines(root.lezQuote)
                            delegate: FactRow {
                                required property var modelData
                                look: root.look
                                key: modelData.key
                                value: modelData.value
                                monospace: modelData.key === "Pays"
                            }
                        }
                        StatusBanner { tone: "problem"; text: Logic.lezQuoteWarning(root.lezQuote) }
                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 12
                            Action {
                                look: root.look
                                strong: true
                                label: "Approve and send"
                                busyLabel: "Approving…"
                                working: root.lezStarting
                                onPressed: root.approveLez()
                            }
                            Action {
                                look: root.look
                                label: "Check the fee again"
                                busyLabel: "Checking the fee…"
                                working: root.lezQuoting
                                enabledNow: !root.lezStarting
                                onPressed: root.quoteLez()
                            }
                            Link {
                                look: root.look
                                text: "Cancel"
                                onPressed: root.cancelLezQuote()
                            }
                        }
                    }
                }

                // The LEZ Wallet upload's progress (one line from chunktech_core per step).
                StatusBanner {
                    visible: root.lezUpload !== null && !root.lezApproving && text !== ""
                    tone: Logic.lezTone(root.lezUpload ? root.lezUpload.state : "")
                    text: root.lezUpload ? Logic.clean(root.lezUpload.progress || "") : ""
                }
                RowLayout {
                    visible: root.lezUpload !== null && (root.lezSending || root.lezUpload.state === "stuck" || root.lezUpload.state === "stopped")
                    Layout.fillWidth: true
                    spacing: 12
                    Action {
                        visible: root.lezUpload !== null && root.lezUpload.state === "stuck"
                        look: root.look
                        label: "Send it again"
                        busyLabel: "Sending…"
                        working: root.lezStarting
                        onPressed: root.approveLez()
                    }
                    Action {
                        visible: root.lezUpload !== null && root.lezUpload.state === "stopped"
                        look: root.look
                        label: "Check the fee again"
                        busyLabel: "Checking the fee…"
                        working: root.lezQuoting
                        onPressed: root.quoteLez()
                    }
                    Link {
                        visible: root.lezSending || (root.lezUpload !== null && root.lezUpload.state === "stuck")
                        look: root.look
                        text: "Stop sending"
                        onPressed: root.stopLez()
                    }
                }
                StatusBanner {
                    tone: "problem"
                    text: root.lezError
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
                StatusBanner {
                    visible: root.namesMissing
                    tone: "plain"
                    text: Logic.LEZ_NAME_NEEDS_NAMES
                }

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
                FactRow { look: root.look; key: "Names module"; value: root.moduleVersion !== "" ? root.moduleVersion : (root.namesMissing ? "Not installed" : "Connecting…") }
                FactRow { visible: root.namesMissing; look: root.look; key: "LEZ Wallet module"; value: root.lezStatus && root.lezStatus.version ? "lez_core " + root.lezStatus.version : "Not found" }
                FactRow { look: root.look; key: "ChunkTech Core"; value: root.coreVersion !== "" ? root.coreVersion : "Connecting…" }
                FactRow { look: root.look; key: "Piece size"; value: "64 KiB (up to " + Logic.formatBytes(Logic.MAX_FILE_BYTES) + " per file, up to 15 in flight)" }
                FactRow { look: root.look; key: "Text record key"; monospace: true; value: "cid" }
            }
        }
    }
}
