package dev.ultimatool.android

import android.Manifest
import android.annotation.SuppressLint
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.view.View
import android.view.ViewGroup
import android.widget.Toast
import android.webkit.ConsoleMessage
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Chat
import androidx.compose.material.icons.filled.Hub
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Terminal
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.lifecycleScope
import androidx.webkit.WebViewAssetLoader
import dev.ultimatool.android.agent.AdapterAuthStatus
import dev.ultimatool.android.agent.HttpProviderClient
import dev.ultimatool.android.agent.HybridLlmClient
import dev.ultimatool.android.agent.LinuxAgentForegroundService
import dev.ultimatool.android.agent.LinuxDelegateClient
import dev.ultimatool.android.agent.LinuxToolExecutor
import dev.ultimatool.android.agent.LocalDaemonEngine
import dev.ultimatool.android.agent.LocalSessionSummary
import dev.ultimatool.android.agent.PendingToolApproval
import dev.ultimatool.android.agent.ProviderKind
import dev.ultimatool.android.agent.RustAuthorizedAdapter
import dev.ultimatool.android.agent.RustBridgeClient
import dev.ultimatool.android.agent.RustBridgeStatus
import dev.ultimatool.android.agent.RustGraphSummary
import dev.ultimatool.android.agent.RustHookItem
import dev.ultimatool.android.agent.ToolCallRequest
import dev.ultimatool.android.agent.UiChatMessage
import kotlinx.coroutines.CompletableDeferred
import dev.ultimatool.android.agent.WorkspaceSyncManager
import dev.ultimatool.android.agent.MapPreviewData
import dev.ultimatool.android.agent.RustChatEventProcessor
import dev.ultimatool.android.agent.RustPendingAsk
import dev.ultimatool.android.agent.RustProtocolItem
import dev.ultimatool.android.harness.LocalJournalEntry
import org.json.JSONObject
import dev.ultimatool.android.daemon.DaemonHubRepository
import dev.ultimatool.android.daemon.DaemonQrParser
import dev.ultimatool.android.daemon.DaemonTarget
import dev.ultimatool.android.daemon.RemoteAgentSession
import dev.ultimatool.android.daemon.RemoteDaemonClient
import dev.ultimatool.android.debug.DebugCallbackClient
import dev.ultimatool.android.debug.DebugRouter
import dev.ultimatool.android.debug.DebugStatusSnapshot
import dev.ultimatool.android.harness.HarnessPipelineMode
import dev.ultimatool.android.harness.LocalJournalStore
import dev.ultimatool.android.harness.PipelineNotificationHelper
import dev.ultimatool.android.linux.DistroCatalog
import dev.ultimatool.android.linux.DistroDownloadManager
import dev.ultimatool.android.linux.DistroLocalHttpServer
import dev.ultimatool.android.linux.JsDispatcher
import dev.ultimatool.android.linux.LinuxJavascriptInterface
import dev.ultimatool.android.linux.LinuxKernelBridgeCore
import dev.ultimatool.android.linux.LinuxRuntimeState
import dev.ultimatool.android.ui.ChatScreen
import dev.ultimatool.android.ui.DaemonSidebarDrawerContent
import dev.ultimatool.android.ui.DaemonsScreen
import dev.ultimatool.android.ui.HarnessWorkspaceScreen
import dev.ultimatool.android.ui.SettingsScreen
import dev.ultimatool.android.ui.SettingsStore
import dev.ultimatool.android.ui.TerminalDetectedLinkBar
import dev.ultimatool.android.ui.TerminalExtraKeysBar
import dev.ultimatool.android.ui.TerminalTopBar
import dev.ultimatool.android.ui.UltimatoolTheme
import dev.ultimatool.android.voice.VoiceInputController
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong

private enum class AppTab(val label: String) {
    CHATS("Chats"),
    DAEMONS("Daemons"),
    TERMINAL("Terminal"),
    SETTINGS("Settings"),
    WORKSPACE("Workspace")
}

class MainActivity : ComponentActivity() {
    private lateinit var distroServer: DistroLocalHttpServer
    private lateinit var downloadManager: DistroDownloadManager
    private lateinit var linuxBridge: LinuxKernelBridgeCore
    private lateinit var delegateClient: LinuxDelegateClient
    private lateinit var rustBridge: RustBridgeClient
    private lateinit var localEngine: LocalDaemonEngine
    private lateinit var workspaceSync: WorkspaceSyncManager
    private lateinit var daemonHub: DaemonHubRepository
    private lateinit var remoteClient: RemoteDaemonClient
    private lateinit var settingsStore: SettingsStore
    private lateinit var journalStore: LocalJournalStore
    private lateinit var notifier: PipelineNotificationHelper
    private lateinit var voiceController: VoiceInputController
    private var debugRouter: DebugRouter? = null
    private var webViewRef: WebView? = null

    private val linuxStateFlow = MutableStateFlow(LinuxRuntimeState())
    private val downloadNoticeFlow = MutableStateFlow<String?>(null)
    private val remoteSessionFlow = MutableStateFlow<Pair<DaemonTarget, RemoteAgentSession>?>(null)
    private val remoteSessionOpenFlow = MutableStateFlow(true)
    private val remoteMessagesFlow = MutableStateFlow<List<UiChatMessage>>(emptyList())
    private val localSessionsFlow = MutableStateFlow<List<LocalSessionSummary>>(emptyList())
    private val adapterAuthFlow = MutableStateFlow<AdapterAuthStatus?>(null)
    private val rustBridgeStatusFlow = MutableStateFlow(RustBridgeStatus())
    private val rustMessagesFlow = MutableStateFlow<List<UiChatMessage>>(emptyList())
    private val rustRunningFlow = MutableStateFlow(false)
    private val rustStatusTextFlow = MutableStateFlow("")
    private val rustPendingApprovalFlow = MutableStateFlow<PendingToolApproval?>(null)
    private val rustPendingAskFlow = MutableStateFlow<RustPendingAsk?>(null)
    private val rustSessionIdFlow = MutableStateFlow<String?>(null)
    private val rustAuthorizedAdaptersFlow = MutableStateFlow<List<RustAuthorizedAdapter>>(emptyList())
    private val rustHooksFlow = MutableStateFlow<List<RustHookItem>>(emptyList())
    private val rustProtocolsFlow = MutableStateFlow<List<RustProtocolItem>>(emptyList())
    private val rustSettingsSnapshotFlow = MutableStateFlow(dev.ultimatool.android.agent.RustSettingsSnapshot())
    private val rustRouterRulesFlow = MutableStateFlow<List<dev.ultimatool.android.agent.RustRouterRule>>(emptyList())
    private val rustProjectCallbacksFlow = MutableStateFlow<List<dev.ultimatool.android.agent.RustProjectCallback>>(emptyList())
    private val rustTunnelStateFlow = MutableStateFlow(dev.ultimatool.android.agent.RustTunnelState())
    private val rustJournalFlow = MutableStateFlow<List<LocalJournalEntry>>(emptyList())
    private val rustGraphFlow = MutableStateFlow(RustGraphSummary(emptyList(), emptyList()))
    private val rustMapPreviewsFlow = MutableStateFlow<Map<Long, MapPreviewData>>(emptyMap())
    private val rustActivePlanFlow = MutableStateFlow<MapPreviewData?>(null)
    private data class StagedAttachment(val name: String, val hostFile: File)
    private val pendingAttachmentsFlow = MutableStateFlow<List<StagedAttachment>>(emptyList())
    private var rustEventSeq = 0L
    private val rustTabIdCounter = AtomicLong(1L)
    @Volatile private var activeRustTabId: Long = 1L
    private var rustPollJob: Job? = null
    private val chatDraftFlow = MutableStateFlow("")
    private val mobileClientId = "android-${Build.MODEL.replace(" ", "_")}"
    private val daemonEventSeqs = ConcurrentHashMap<String, Long>()
    private val lastProvisionedDistroLock = Any()
    private var lastProvisionedDistro: String? = null
    private var initialDebianAutoTriggered = false
    private val linuxBootInitStarted = java.util.concurrent.atomic.AtomicBoolean(false)
    private val cliProvisioningInProgress = java.util.concurrent.atomic.AtomicBoolean(false)
    private val cliProvisioningProviderIdFlow = MutableStateFlow<String?>(null)
    private val cliProvisioningStatusFlow = MutableStateFlow<String?>(null)

    private val requestMicPermission = registerForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { granted ->
        if (granted) {
            voiceController.startHoldToSpeak(settingsStore.settings.value.sttLanguage)
        }
    }

    private val requestNotifPermission = registerForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { }

    private val pickAttachmentsLauncher = registerForActivityResult(
        ActivityResultContracts.OpenMultipleDocuments()
    ) { uris ->
        if (uris.isNullOrEmpty()) return@registerForActivityResult
        lifecycleScope.launch(Dispatchers.IO) {
            val attachDir = File(File(filesDir, "persist"), "attachments").apply { mkdirs() }
            val added = mutableListOf<StagedAttachment>()
            for (uri in uris) {
                runCatching {
                    val rawName = queryDisplayName(uri) ?: "file-${System.currentTimeMillis()}"
                    val safeName = rawName.replace(Regex("[^A-Za-z0-9._-]"), "_").ifBlank { "attachment" }
                    val outFile = File(attachDir, "${System.currentTimeMillis()}-$safeName")
                    contentResolver.openInputStream(uri)?.use { input ->
                        outFile.outputStream().use { output -> input.copyTo(output) }
                    }
                    if (outFile.isFile && outFile.length() > 0L) {
                        added.add(StagedAttachment(name = rawName, hostFile = outFile))
                    }
                }
            }
            if (added.isNotEmpty()) {
                pendingAttachmentsFlow.value = pendingAttachmentsFlow.value + added
                runOnUiThread {
                    Toast.makeText(
                        this@MainActivity,
                        "Attached ${added.joinToString(", ") { it.name }}",
                        Toast.LENGTH_SHORT
                    ).show()
                }
            }
        }
    }

    private val qrScanLauncher = registerForActivityResult(ScanContract()) { result ->
        val raw = result.contents ?: return@registerForActivityResult
        val parsed = DaemonQrParser.parse(raw)
        if (parsed != null) {
            val added = daemonHub.addRemoteDaemon(parsed.name, parsed.baseUrl, parsed.bearerToken)
            refreshRemoteDaemon(added)
            Toast.makeText(this, "Paired ${parsed.name}", Toast.LENGTH_SHORT).show()
        } else {
            Toast.makeText(this, "Not a valid Ultimatool pairing QR code", Toast.LENGTH_SHORT).show()
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val distrosDir = File(filesDir, "distros").apply { mkdirs() }
        ensureBundledAlpine(distrosDir)
        distroServer = DistroLocalHttpServer(distrosDir)
        distroServer.start()
        downloadManager = DistroDownloadManager(distrosDir)

        settingsStore = SettingsStore(File(filesDir, "settings.json"))
        journalStore = LocalJournalStore(File(filesDir, "journal.json"))
        notifier = PipelineNotificationHelper(this)
        daemonHub = DaemonHubRepository(File(filesDir, "daemons.json"))
        remoteClient = RemoteDaemonClient()

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val hasNotif = ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) ==
                PackageManager.PERMISSION_GRANTED
            if (!hasNotif) {
                requestNotifPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
            }
        }
        startRemotePollingLoop()
        startAutoWorkspaceSaveLoop()

        linuxBridge = LinuxKernelBridgeCore(
            dispatcher = object : JsDispatcher {
                override fun evaluateJs(script: String) {
                    runOnUiThread {
                        webViewRef?.evaluateJavascript(script, null)
                    }
                }
            },
            onStateUpdated = { updated ->
                linuxStateFlow.value = updated
                if (updated.status == "running") {
                    if (updated.distroId != "debian" && settingsStore.settings.value.distroId == "debian") {
                        // Still on temporary Alpine while Debian 13 downloads/boots — do not clear Installing status or run Alpine restore
                        cliProvisioningStatusFlow.value = downloadNoticeFlow.value ?: "Booting Debian 13…"
                    } else if (linuxBootInitStarted.compareAndSet(false, true)) {
                        lifecycleScope.launch(Dispatchers.IO) {
                            initializePersistentStorage()
                            ensureLocalPathsReady()
                            refreshAdapterAuthStatus(settingsStore.settings.value.providerKind)
                            if (updated.distroId == "debian") {
                                bootRustBackendInDebian()
                                provisionProviderClis(updated.distroId)
                            } else {
                                cliProvisioningStatusFlow.value = null
                            }
                            provisionBasePackages(updated.distroId)
                            refreshAdapterAuthStatus(settingsStore.settings.value.providerKind)
                        }
                    }
                } else if (updated.status == "booting") {
                    linuxBootInitStarted.set(false)
                    lastProvisionedDistro = null
                    rustBridgeStatusFlow.value = RustBridgeStatus()
                }
            },
            onOpenUrlRequested = { url -> openExternalUrl(url) }
        )
        workspaceSync = WorkspaceSyncManager(
            linux = linuxBridge,
            hostArchiveFile = File(filesDir, "workspace.tar.gz"),
            persistBaseUrlProvider = { distroServer.guestHostBaseUrl() }
        )
        delegateClient = LinuxDelegateClient(linuxBridge)
        rustBridge = RustBridgeClient(
            linux = linuxBridge,
            persistDir = File(filesDir, "persist"),
            persistBaseUrlProvider = { distroServer.guestHostBaseUrl() }
        )
        localEngine = LocalDaemonEngine(
            llmClient = HybridLlmClient(
                httpClient = HttpProviderClient(),
                delegateClient = delegateClient
            ),
            toolExecutor = LinuxToolExecutor(linuxBridge),
            storageDir = File(filesDir, "sessions")
        )
        localSessionsFlow.value = localEngine.listSessions()

        // Live-in-input STT (journal#3173): streams directly into chatDraftFlow as user speaks
        voiceController = VoiceInputController(
            context = this,
            onLiveText = { live ->
                chatDraftFlow.value = live
            },
            onCommitText = { finalText ->
                if (settingsStore.settings.value.voiceAutoSendOnRelease) {
                    chatDraftFlow.value = ""
                    handleSendMessage(finalText)
                } else {
                    chatDraftFlow.value = finalText
                }
            }
        )

        if (BuildConfig.DEBUG) {
            debugRouter = DebugRouter(
                isDebugBuild = BuildConfig.DEBUG,
                bearerToken = "ultimatool-debug",
                statusProvider = {
                    DebugStatusSnapshot(
                        activeMode = "ultimatool-android-v2",
                        terminalStatus = linuxStateFlow.value.status,
                        vmProfileCount = daemonHub.daemons.value.size,
                        stepDebugEnabled = false,
                        approvedSteps = 0
                    )
                }
            ).also {
                runCatching { it.start() }
            }
            DebugCallbackClient.emitAsync("android:ultimatool-started", "Ultimatool Android v2 MainActivity started")
        }

        val assetLoader = WebViewAssetLoader.Builder()
            .addPathHandler("/assets/", WebViewAssetLoader.AssetsPathHandler(this))
            .build()

        val permanentWebView = WebView(this).apply {
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
            )
            isFocusable = true
            isFocusableInTouchMode = true
            setBackgroundColor(android.graphics.Color.parseColor("#0B0D12"))
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            settings.allowFileAccess = false
            settings.cacheMode = WebSettings.LOAD_DEFAULT
            addJavascriptInterface(LinuxJavascriptInterface(linuxBridge), "UltimatoolAndroid")
            addJavascriptInterface(LinuxJavascriptInterface(linuxBridge), "LinuxBoxAndroid")
            webChromeClient = object : WebChromeClient() {
                override fun onConsoleMessage(msg: ConsoleMessage?): Boolean {
                    msg?.message()?.let { linuxBridge.onRuntimeLog(it) }
                    return super.onConsoleMessage(msg)
                }
            }
            webViewClient = object : WebViewClient() {
                override fun shouldOverrideUrlLoading(
                    view: WebView?,
                    request: WebResourceRequest?
                ): Boolean {
                    val uri = request?.url ?: return false
                    if (uri.host == "appassets.androidplatform.net") return false
                    openExternalUrl(uri.toString())
                    return true
                }

                override fun shouldInterceptRequest(
                    view: WebView?,
                    request: WebResourceRequest?
                ): WebResourceResponse? {
                    val uri = request?.url ?: return null
                    val resp = assetLoader.shouldInterceptRequest(uri) ?: return null
                    if (uri.path?.endsWith(".wasm") == true) {
                        resp.mimeType = "application/wasm"
                    }
                    return resp
                }

                override fun onPageFinished(view: WebView?, url: String?) {
                    super.onPageFinished(view, url)
                    url?.let { linuxBridge.onWebViewReady(it) }
                }
            }
            val debianFile = File(distrosDir, DistroCatalog.DEBIAN.fileName ?: "debian.erofs")
            val bootDebianDirectly = settingsStore.settings.value.distroId == "debian" &&
                debianFile.isFile && debianFile.length() > 1_000_000L
            val initialDistroId = if (bootDebianDirectly) "debian" else "alpine"
            val initialDistroFile = if (bootDebianDirectly) debianFile.name else "alpine.erofs"
            val initialDistroName = if (bootDebianDirectly) "Debian 13 (glibc)" else "Alpine 3.24"
            linuxBridge.setDistroId(initialDistroId)
            val distroUrl = Uri.encode(distroServer.distroUrl(initialDistroFile))
            val netBase = Uri.encode(distroServer.baseUrl())
            loadUrl(
                "https://appassets.androidplatform.net/assets/web-runtime/index.html" +
                    "?distro=$distroUrl&distroName=${Uri.encode(initialDistroName)}&netBase=$netBase"
            )
            if (settingsStore.settings.value.distroId == "debian" && !bootDebianDirectly && !initialDebianAutoTriggered) {
                initialDebianAutoTriggered = true
                cliProvisioningStatusFlow.value = "Downloading Debian 13…"
                bootDebianWithDownload()
            }
        }
        webViewRef = permanentWebView

        setContent {
            val settings by settingsStore.settings.collectAsState()
            val linuxState by linuxStateFlow.collectAsState()
            val downloadNotice by downloadNoticeFlow.collectAsState()
            val localState by localEngine.state.collectAsState()
            val localSessions by localSessionsFlow.collectAsState()
            val adapterAuth by adapterAuthFlow.collectAsState()
            val cliProvisioningProviderId by cliProvisioningProviderIdFlow.collectAsState()
            val cliProvisioningStatus by cliProvisioningStatusFlow.collectAsState()
            val rustStatus by rustBridgeStatusFlow.collectAsState()
            val rustMessages by rustMessagesFlow.collectAsState()
            val rustRunning by rustRunningFlow.collectAsState()
            val rustStatusText by rustStatusTextFlow.collectAsState()
            val rustPendingApproval by rustPendingApprovalFlow.collectAsState()
            val rustPendingAsk by rustPendingAskFlow.collectAsState()
            val rustSessionId by rustSessionIdFlow.collectAsState()
            val rustAuthorizedAdapters by rustAuthorizedAdaptersFlow.collectAsState()
            val rustHooks by rustHooksFlow.collectAsState()
            val rustProtocols by rustProtocolsFlow.collectAsState()
            val rustSettingsSnapshot by rustSettingsSnapshotFlow.collectAsState()
            val rustRouterRules by rustRouterRulesFlow.collectAsState()
            val rustProjectCallbacks by rustProjectCallbacksFlow.collectAsState()
            val rustTunnelState by rustTunnelStateFlow.collectAsState()
            val rustJournal by rustJournalFlow.collectAsState()
            val rustGraph by rustGraphFlow.collectAsState()
            val rustMapPreviews by rustMapPreviewsFlow.collectAsState()
            val rustActivePlan by rustActivePlanFlow.collectAsState()
            val pendingAttachments by pendingAttachmentsFlow.collectAsState()
            val daemons by daemonHub.daemons.collectAsState()
            val activeDaemonId by daemonHub.activeDaemonId.collectAsState()
            val voiceState by voiceController.state.collectAsState()
            val activeRemote by remoteSessionFlow.collectAsState()
            val remoteSessionOpen by remoteSessionOpenFlow.collectAsState()
            val remoteMessages by remoteMessagesFlow.collectAsState()
            val journalEntries by journalStore.entries.collectAsState()
            val knowledgeNodes by journalStore.knowledgeNodes.collectAsState()
            val flowchartSteps by journalStore.flowchartSteps.collectAsState()
            val draftText by chatDraftFlow.collectAsState()
            var activeTab by remember { mutableStateOf(AppTab.CHATS) }
            val drawerState = rememberDrawerState(DrawerValue.Closed)
            val uiScope = rememberCoroutineScope()

            UltimatoolTheme(darkTheme = settings.darkTheme) {
                ModalNavigationDrawer(
                    drawerState = drawerState,
                    drawerContent = {
                        DaemonSidebarDrawerContent(
                            linuxDistroLabel = if (linuxState.distroId == "debian") "Debian 13" else "Alpine 7.3",
                            linuxStatus = linuxState.status,
                            localSessions = localSessions,
                            activeLocalSessionId = rustSessionId ?: localState.sessionId,
                            daemons = daemons,
                            activeRemoteKey = activeRemote?.let { "${it.first.id}:${it.second.id}" },
                            darkTheme = settings.darkTheme,
                            onNewLocalChat = {
                                remoteSessionFlow.value = null
                                rustPollJob?.cancel()
                                rustPollJob = null
                                rustRunningFlow.value = false
                                rustStatusTextFlow.value = ""
                                rustPendingApprovalFlow.value = null
                                rustPendingAskFlow.value = null
                                rustActivePlanFlow.value = null
                                rustSessionIdFlow.value = null
                                rustMessagesFlow.value = emptyList()
                                activeRustTabId = rustTabIdCounter.incrementAndGet()
                                if (!rustStatus.isReady) {
                                    localEngine.newSession()
                                    localSessionsFlow.value = localEngine.listSessions()
                                }
                                activeTab = AppTab.CHATS
                                uiScope.launch { drawerState.close() }
                            },
                            onSelectLocalSession = { sessionId ->
                                remoteSessionFlow.value = null
                                rustPollJob?.cancel()
                                rustPollJob = null
                                rustRunningFlow.value = false
                                rustStatusTextFlow.value = ""
                                rustPendingApprovalFlow.value = null
                                rustPendingAskFlow.value = null
                                if (rustStatus.isReady) {
                                    val newTab = rustTabIdCounter.incrementAndGet()
                                    activeRustTabId = newTab
                                    rustSessionIdFlow.value = sessionId
                                    lifecycleScope.launch(Dispatchers.IO) {
                                        rustBridge.chatAttach(newTab, sessionId)
                                        rustBridge.projectSessionMessages(sessionId).onSuccess { msgs ->
                                            rustMessagesFlow.value = msgs
                                            preloadMapPreviews(msgs)
                                        }
                                    }
                                } else {
                                    localEngine.loadSession(sessionId)
                                }
                                activeTab = AppTab.CHATS
                                uiScope.launch { drawerState.close() }
                            },
                            onSelectRemoteAgent = { target, agent ->
                                openRemoteChatView(target, agent)
                                activeTab = AppTab.CHATS
                                uiScope.launch { drawerState.close() }
                            },
                            onRefreshRemote = { target -> refreshRemoteDaemon(target) },
                            onOpenHarnessWorkspace = {
                                activeTab = AppTab.WORKSPACE
                                uiScope.launch { drawerState.close() }
                            },
                            onOpenDaemonsHub = {
                                activeTab = AppTab.DAEMONS
                                uiScope.launch { drawerState.close() }
                            },
                            onOpenSettings = {
                                activeTab = AppTab.SETTINGS
                                uiScope.launch { drawerState.close() }
                            },
                            onToggleTheme = {
                                settingsStore.update { it.copy(darkTheme = !it.darkTheme) }
                            }
                        )
                    }
                ) {
                    Scaffold(
                        bottomBar = {
                            NavigationBar {
                                NavigationBarItem(
                                    selected = activeTab == AppTab.CHATS || activeTab == AppTab.WORKSPACE,
                                    onClick = { activeTab = AppTab.CHATS },
                                    icon = { Icon(Icons.AutoMirrored.Filled.Chat, contentDescription = null) },
                                    label = { Text(AppTab.CHATS.label) }
                                )
                                NavigationBarItem(
                                    selected = activeTab == AppTab.DAEMONS,
                                    onClick = { activeTab = AppTab.DAEMONS },
                                    icon = { Icon(Icons.Default.Hub, contentDescription = null) },
                                    label = { Text(AppTab.DAEMONS.label) }
                                )
                                NavigationBarItem(
                                    selected = activeTab == AppTab.TERMINAL,
                                    onClick = { activeTab = AppTab.TERMINAL },
                                    icon = { Icon(Icons.Default.Terminal, contentDescription = null) },
                                    label = { Text(AppTab.TERMINAL.label) }
                                )
                                NavigationBarItem(
                                    selected = activeTab == AppTab.SETTINGS,
                                    onClick = { activeTab = AppTab.SETTINGS },
                                    icon = { Icon(Icons.Default.Settings, contentDescription = null) },
                                    label = { Text(AppTab.SETTINGS.label) }
                                )
                            }
                        }
                    ) { padding ->
                        Box(
                            modifier = Modifier
                                .fillMaxSize()
                                .padding(padding)
                        ) {
                            // Permanent root Linux WebView: NEVER unmounted across tab switches!
                            Column(modifier = Modifier.fillMaxSize()) {
                                if (activeTab == AppTab.TERMINAL) {
                                    TerminalTopBar(
                                        status = linuxState.status,
                                        distroId = linuxState.distroId,
                                        downloadNotice = downloadNotice,
                                        onOpenDrawer = { uiScope.launch { drawerState.open() } },
                                        onBootAlpine = {
                                            linuxBridge.bootDistro(
                                                "alpine",
                                                distroServer.distroUrl("alpine.erofs"),
                                                "Alpine 3.24"
                                            )
                                        },
                                        onBootDebian = { bootDebianWithDownload() },
                                        onInstallDevTools = { linuxBridge.installDevTools("auto") }
                                    )
                                    linuxState.lastDetectedUrl?.let { detectedUrl ->
                                        TerminalDetectedLinkBar(
                                            url = detectedUrl,
                                            onOpen = { openExternalUrl(detectedUrl) },
                                            onCopy = { copyToClipboard(detectedUrl) },
                                            onDismiss = { linuxBridge.dismissDetectedUrl() }
                                        )
                                    }
                                }
                                AndroidView(
                                    factory = { permanentWebView },
                                    update = { wv ->
                                        val isTerm = activeTab == AppTab.TERMINAL
                                        wv.visibility = if (isTerm) View.VISIBLE else View.INVISIBLE
                                        if (isTerm) {
                                            wv.requestLayout()
                                            wv.post {
                                                wv.evaluateJavascript("window.dispatchEvent(new Event('resize'));", null)
                                            }
                                        }
                                    },
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .weight(1f)
                                )
                                if (activeTab == AppTab.TERMINAL) {
                                    TerminalExtraKeysBar(
                                        onSendSequence = { seq -> linuxBridge.sendTerminalInput(seq) },
                                        readClipboard = { readClipboardText() }
                                    )
                                }
                            }

                            when (activeTab) {
                                AppTab.CHATS -> {
                                    val remotePair = activeRemote
                                    val useRustLocal = remotePair == null && rustStatus.isReady
                                    val targetLabel = if (remotePair != null) {
                                        "${remotePair.first.name} · ${remotePair.second.nick ?: remotePair.second.title}"
                                    } else if (rustStatus.isReady) {
                                        "Rust Daemon · Debian 13"
                                    } else {
                                        "Local Linux · ${if (linuxState.distroId == "debian") "Debian 13" else "Alpine 7.3"}"
                                    }
                                    val modelLabel = if (remotePair != null) {
                                        listOfNotNull(remotePair.second.adapter, remotePair.second.model)
                                            .joinToString(" · ")
                                            .ifBlank { remotePair.first.baseUrl }
                                    } else {
                                        "${settings.providerKind.id} · ${settings.model}"
                                    }
                                    ChatScreen(
                                        activeTargetLabel = targetLabel,
                                        activeModelLabel = modelLabel,
                                        connected = if (remotePair != null) remoteSessionOpen else linuxState.status == "running",
                                        pipelineMode = settings.pipelineMode,
                                        darkTheme = settings.darkTheme,
                                        showDotGrid = settings.showDotGrid,
                                        messages = when {
                                            remotePair != null -> remoteMessages
                                            useRustLocal -> rustMessages
                                            else -> localState.messages
                                        },
                                        draftText = draftText,
                                        running = when {
                                            remotePair != null -> false
                                            useRustLocal -> rustRunning
                                            else -> localState.running
                                        },
                                        statusText = if (useRustLocal) rustStatusText else localState.statusText,
                                        provisioningStatus = if (remotePair == null) cliProvisioningStatus else null,
                                        remoteClosedHostName = if (remotePair != null && !remoteSessionOpen) remotePair.first.name else null,
                                        onOpenRemoteSession = if (remotePair != null && !remoteSessionOpen) {
                                            { triggerOpenRemote(remotePair.first, remotePair.second) }
                                        } else {
                                            null
                                        },
                                        pendingApproval = when {
                                            remotePair != null -> null
                                            useRustLocal -> rustPendingApproval
                                            else -> localState.pendingApproval
                                        },
                                        pendingAsk = if (useRustLocal) rustPendingAsk else null,
                                        activePlan = if (useRustLocal) rustActivePlan else null,
                                        mapPreviews = if (useRustLocal) rustMapPreviews else emptyMap(),
                                        pendingAttachments = pendingAttachments.map { it.name },
                                        voiceState = voiceState,
                                        onDraftChange = { chatDraftFlow.value = it },
                                        onOpenDrawer = { uiScope.launch { drawerState.open() } },
                                        onToggleTheme = { settingsStore.update { it.copy(darkTheme = !it.darkTheme) } },
                                        onOpenSettings = { activeTab = AppTab.SETTINGS },
                                        onOpenWorkspace = { activeTab = AppTab.WORKSPACE },
                                        onExportMd = { mdText -> exportMarkdownToDownloads(mdText) },
                                        onAttachClick = {
                                            runCatching { pickAttachmentsLauncher.launch(arrayOf("*/*")) }
                                                .onFailure { err ->
                                                    Toast.makeText(
                                                        this@MainActivity,
                                                        "File picker unavailable: ${err.message}",
                                                        Toast.LENGTH_SHORT
                                                    ).show()
                                                }
                                        },
                                        onRemoveAttachment = { idx ->
                                            val cur = pendingAttachmentsFlow.value
                                            if (idx in cur.indices) {
                                                pendingAttachmentsFlow.value = cur.filterIndexed { i, _ -> i != idx }
                                            }
                                        },
                                        onDismissActivePlan = { rustActivePlanFlow.value = null },
                                        onSendText = { text ->
                                            if (text.trim() == "/clear") {
                                                rustMessagesFlow.value = emptyList()
                                            } else {
                                                handleSendMessage(text)
                                            }
                                        },
                                        onStopRun = if (useRustLocal) {
                                            { handleStopRustChat() }
                                        } else {
                                            null
                                        },
                                        onResolveApproval = { allow ->
                                            if (useRustLocal) {
                                                rustPendingApprovalFlow.value = null
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    rustBridge.chatAnswer(activeRustTabId, if (allow) "once" else "deny")
                                                }
                                            } else {
                                                localEngine.resolveApproval(allow)
                                            }
                                        },
                                        onAnswerAsk = { answer ->
                                            val askTab = rustPendingAskFlow.value?.tabId ?: activeRustTabId
                                            rustPendingAskFlow.value = null
                                            lifecycleScope.launch(Dispatchers.IO) {
                                                rustBridge.chatAnswer(askTab, answer)
                                            }
                                        },
                                        onVoiceHoldStart = { startVoiceHold() },
                                        onVoiceHoldRelease = { voiceController.releaseHoldToSpeak() }
                                    )
                                }
                                AppTab.TERMINAL -> Unit
                                AppTab.DAEMONS -> {
                                    DaemonsScreen(
                                        daemons = daemons,
                                        activeDaemonId = activeDaemonId,
                                        linuxStatus = linuxState.status,
                                        darkTheme = settings.darkTheme,
                                        showDotGrid = settings.showDotGrid,
                                        onOpenDrawer = { uiScope.launch { drawerState.open() } },
                                        onScanQr = { startQrScan() },
                                        onAddRemote = { name, url, token ->
                                            val added = daemonHub.addRemoteDaemon(name, url, token)
                                            refreshRemoteDaemon(added)
                                        },
                                        onRefreshRemote = { target -> refreshRemoteDaemon(target) },
                                        onRemoveRemote = { id -> daemonHub.removeRemoteDaemon(id) },
                                        onSelectLocal = {
                                            daemonHub.selectDaemon(DaemonHubRepository.LOCAL_DAEMON_ID)
                                            remoteSessionFlow.value = null
                                            activeTab = AppTab.CHATS
                                        },
                                        onSelectRemoteAgent = { target, agent ->
                                            openRemoteChatView(target, agent)
                                            activeTab = AppTab.CHATS
                                        }
                                    )
                                }
                                AppTab.SETTINGS -> {
                                    LaunchedEffect(settings.providerKind, linuxState.status, rustStatus.state) {
                                        if (rustStatus.isReady) {
                                            lifecycleScope.launch(Dispatchers.IO) { refreshRustBackendState() }
                                        }
                                        if (settings.providerKind.isLinuxDelegate && linuxState.status == "running") {
                                            refreshAdapterAuthStatus(settings.providerKind)
                                        }
                                    }
                                    SettingsScreen(
                                        settings = settings,
                                        daemons = daemons,
                                        adapterAuth = adapterAuth,
                                        installingProviderId = cliProvisioningProviderId,
                                        cliProvisioningStatus = cliProvisioningStatus,
                                        rustBridgeStatus = rustStatus,
                                        rustAuthorizedAdapters = rustAuthorizedAdapters,
                                        rustHooks = rustHooks,
                                        rustProtocols = rustProtocols,
                                        rustSnapshot = rustSettingsSnapshot,
                                        rustRouterRules = rustRouterRules,
                                        rustProjectCallbacks = rustProjectCallbacks,
                                        rustTunnelState = rustTunnelState,
                                        localSessions = localSessions,
                                        rustActions = dev.ultimatool.android.ui.RustSettingsActions(
                                            onSaveDefaults = { patch ->
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    rustBridge.saveSettingsDefaults(patch)
                                                    rustBridge.settingsSnapshotParsed().onSuccess { rustSettingsSnapshotFlow.value = it }
                                                }
                                            },
                                            onSaveCommsAdmin = { patch ->
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    rustBridge.saveCommsAdminSettings(patch)
                                                    rustBridge.settingsSnapshotParsed().onSuccess { rustSettingsSnapshotFlow.value = it }
                                                }
                                            },
                                            onSyncMcp = {
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    rustBridge.syncMcpServers()
                                                    rustBridge.settingsSnapshotParsed().onSuccess { rustSettingsSnapshotFlow.value = it }
                                                }
                                            },
                                            onSaveRouterRules = { rules ->
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    rustBridge.saveRouterRules(rules)
                                                    rustBridge.routerRules().onSuccess { rustRouterRulesFlow.value = it }
                                                }
                                            },
                                            onTunnelAction = { action ->
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    rustBridge.dashboardTunnelAction(action).onSuccess { rustTunnelStateFlow.value = it }
                                                }
                                            },
                                            onReloadCallbacks = {
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    rustBridge.reloadCallbacks()
                                                    rustBridge.projectCallbacksList(activeRustTabId).onSuccess { rustProjectCallbacksFlow.value = it }
                                                }
                                            },
                                            onToggleCallback = { name, on, approve ->
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    rustBridge.callbackApproveAndSubscribe(activeRustTabId, name, on, approve)
                                                    rustBridge.projectCallbacksList(activeRustTabId).onSuccess { rustProjectCallbacksFlow.value = it }
                                                }
                                            },
                                            onTelegramStepDown = {
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    rustBridge.telegramMeshStepDown()
                                                    rustBridge.settingsSnapshotParsed().onSuccess { rustSettingsSnapshotFlow.value = it }
                                                }
                                            },
                                            onManageProfile = { action, name ->
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    rustBridge.profileManage(action, name)
                                                    rustBridge.settingsSnapshotParsed().onSuccess { rustSettingsSnapshotFlow.value = it }
                                                }
                                            },
                                            onCreateHook = { name, event, scope, text ->
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    rustBridge.hooksCreate(name, event, scope, text = text)
                                                    rustBridge.hooksList().onSuccess { rustHooksFlow.value = it }
                                                }
                                            },
                                            onDeleteHook = { name, scope ->
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    rustBridge.hooksDelete(name, scope)
                                                    rustBridge.hooksList().onSuccess { rustHooksFlow.value = it }
                                                }
                                            },
                                            onMigrateJournal = { adapter, url, db, user, pass ->
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    val res = rustBridge.journalMigrate(adapter, url, db, user, pass)
                                                    runOnUiThread {
                                                        val msg = if (res.isSuccess) "Journal migration complete" else "Migration failed: ${res.exceptionOrNull()?.message}"
                                                        Toast.makeText(this@MainActivity, msg, Toast.LENGTH_LONG).show()
                                                    }
                                                    rustBridge.settingsSnapshotParsed().onSuccess { rustSettingsSnapshotFlow.value = it }
                                                }
                                            },
                                            onOpenChatSession = { sid ->
                                                activeTab = AppTab.CHATS
                                                rustSessionIdFlow.value = sid
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    rustBridge.projectSessionMessages(sid).onSuccess { msgs ->
                                                        rustMessagesFlow.value = msgs
                                                        preloadMapPreviews(msgs)
                                                    }
                                                }
                                            },
                                            onExportChatZip = { sid ->
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    val res = rustBridge.chatDumpZip(sid)
                                                    runOnUiThread {
                                                        val msg = res.getOrNull()?.optString("path")?.takeIf { it.isNotBlank() }
                                                            ?.let { "Exported: $it" }
                                                            ?: "Export failed: ${res.exceptionOrNull()?.message}"
                                                        Toast.makeText(this@MainActivity, msg, Toast.LENGTH_LONG).show()
                                                    }
                                                }
                                            },
                                            onDeleteChatSession = { sid ->
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    rustBridge.chatDeleteSession(sid)
                                                    rustBridge.projectSessions().onSuccess { localSessionsFlow.value = it }
                                                }
                                            },
                                            onStopMonitor = { id ->
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    rustBridge.monitorStop(id)
                                                    rustBridge.settingsSnapshotParsed().onSuccess { rustSettingsSnapshotFlow.value = it }
                                                }
                                            },
                                            onManageTeam = { action, name, admin, remote ->
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    rustBridge.teamManage(action, name, admin, remote)
                                                    rustBridge.settingsSnapshotParsed().onSuccess { rustSettingsSnapshotFlow.value = it }
                                                }
                                            }
                                        ),
                                        onToggleRustHook = { name, scope, enabled ->
                                            lifecycleScope.launch(Dispatchers.IO) {
                                                rustBridge.hooksToggle(name, scope, enabled)
                                                rustBridge.hooksList().onSuccess { rustHooksFlow.value = it }
                                            }
                                        },
                                        onRefreshAdapterAuth = {
                                            lifecycleScope.launch(Dispatchers.IO) {
                                                if (rustStatus.isReady) {
                                                    refreshRustBackendState()
                                                } else if (linuxState.status == "running" && linuxState.distroId == "debian") {
                                                    bootRustBackendInDebian()
                                                }
                                            }
                                            refreshAdapterAuthStatus(settings.providerKind)
                                        },
                                        onOpenDrawer = { uiScope.launch { drawerState.open() } },
                                        onOpenDaemonsHub = { activeTab = AppTab.DAEMONS },
                                        onScanQr = { startQrScan() },
                                        onRunInTerminal = { cmd ->
                                            activeTab = AppTab.TERMINAL
                                            runCommandInTerminalEnsuringDistro(cmd)
                                        },
                                        onUpdate = { transform ->
                                            settingsStore.update(transform)
                                            syncSettingsToRustBackend(settingsStore.settings.value)
                                        }
                                    )
                                }
                                AppTab.WORKSPACE -> {
                                    val useRustWorkspace = activeRemote == null && rustStatus.isReady
                                    val scopeId = activeRemote?.let { "${it.first.id}:${it.second.id}" }
                                        ?: rustSessionId?.let { "rust:$it" }
                                        ?: "local:${localState.sessionId}"
                                    val scopeLabel = activeRemote?.let {
                                        "${it.first.name} · ${it.second.nick ?: it.second.title}"
                                    } ?: if (useRustWorkspace) {
                                        "Rust Daemon · /workspace"
                                    } else {
                                        val title = localSessions.firstOrNull { it.id == localState.sessionId }?.title
                                            ?: localState.sessionId
                                        "Local Linux · $title"
                                    }
                                    LaunchedEffect(useRustWorkspace) {
                                        if (useRustWorkspace) {
                                            lifecycleScope.launch(Dispatchers.IO) { refreshRustBackendState() }
                                        }
                                    }
                                    HarnessWorkspaceScreen(
                                        scopeLabel = scopeLabel,
                                        entries = if (useRustWorkspace) rustJournal else journalEntries.filter { it.scopeId == scopeId },
                                        knowledgeNodes = if (useRustWorkspace) rustGraph.knowledgeNodes else knowledgeNodes.filter { it.scopeId == scopeId },
                                        flowchartSteps = if (useRustWorkspace) rustGraph.flowchartSteps else flowchartSteps.filter { it.scopeId == scopeId },
                                        darkTheme = settings.darkTheme,
                                        showDotGrid = settings.showDotGrid,
                                        onOpenDrawer = { uiScope.launch { drawerState.open() } },
                                        onAddJournalEntry = { cat, body, flags ->
                                            if (useRustWorkspace) {
                                                lifecycleScope.launch(Dispatchers.IO) {
                                                    rustBridge.journalAddTodo(body, listOf(cat))
                                                    rustBridge.journalBrowse().onSuccess { rustJournalFlow.value = it }
                                                }
                                            } else {
                                                journalStore.add(cat, body, flags, scopeId = scopeId)
                                            }
                                        },
                                        onCloseEntry = { id -> journalStore.close(id, "Closed on Android") },
                                        onAddKnowledgeNode = { kind, title, detail ->
                                            journalStore.addKnowledgeNode(scopeId, kind, title, detail)
                                        },
                                        onAddFlowchartStep = { title ->
                                            journalStore.addFlowchartStep(scopeId, title)
                                        },
                                        onCycleFlowchartStepStatus = { id, nextStatus ->
                                            journalStore.setFlowchartStepStatus(id, nextStatus)
                                        }
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    private fun startVoiceHold() {
        val hasPerm = ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO) ==
            PackageManager.PERMISSION_GRANTED
        if (!hasPerm) {
            requestMicPermission.launch(Manifest.permission.RECORD_AUDIO)
            return
        }
        voiceController.startHoldToSpeak(settingsStore.settings.value.sttLanguage)
    }

    private fun openExternalUrl(url: String) {
        runOnUiThread {
            val uri = Uri.parse(url)
            try {
                // Prefer Google Chrome explicitly so OAuth redirects & cookies work reliably
                val chromeIntent = Intent(Intent.ACTION_VIEW, uri).apply {
                    setPackage("com.android.chrome")
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
                startActivity(chromeIntent)
            } catch (_: Throwable) {
                try {
                    val fallbackIntent = Intent(Intent.ACTION_VIEW, uri).apply {
                        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    }
                    startActivity(fallbackIntent)
                } catch (t: Throwable) {
                    copyToClipboard(url)
                    Toast.makeText(
                        this,
                        "Copied URL to clipboard (${t.message ?: "no browser"})",
                        Toast.LENGTH_LONG
                    ).show()
                }
            }
        }
    }

    private fun copyToClipboard(text: String) {
        runOnUiThread {
            try {
                val cm = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                cm?.setPrimaryClip(ClipData.newPlainText("Ultimatool URL", text))
                Toast.makeText(this, "Copied to clipboard", Toast.LENGTH_SHORT).show()
            } catch (_: Throwable) {
            }
        }
    }

    private fun exportMarkdownToDownloads(markdown: String) {
        val fileName = "ultimatool-${System.currentTimeMillis()}.md"
        lifecycleScope.launch(Dispatchers.IO) {
            val savedPath = runCatching {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    val values = ContentValues().apply {
                        put(MediaStore.Downloads.DISPLAY_NAME, fileName)
                        put(MediaStore.Downloads.MIME_TYPE, "text/markdown")
                        put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS)
                    }
                    val uri = contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                        ?: throw IllegalStateException("MediaStore insert returned null")
                    contentResolver.openOutputStream(uri)?.use { out ->
                        out.write(markdown.toByteArray(Charsets.UTF_8))
                    } ?: throw IllegalStateException("Could not open output stream")
                    "Downloads/$fileName"
                } else {
                    @Suppress("DEPRECATION")
                    val dir = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS)
                    dir.mkdirs()
                    val outFile = File(dir, fileName)
                    outFile.writeText(markdown, Charsets.UTF_8)
                    outFile.absolutePath
                }
            }
            runOnUiThread {
                if (savedPath.isSuccess) {
                    Toast.makeText(this@MainActivity, "Saved ${savedPath.getOrNull()}", Toast.LENGTH_LONG).show()
                } else {
                    copyToClipboard(markdown)
                    Toast.makeText(
                        this@MainActivity,
                        "Download failed (${savedPath.exceptionOrNull()?.message ?: "copied to clipboard"})",
                        Toast.LENGTH_LONG
                    ).show()
                }
            }
        }
    }

    private fun readClipboardText(): String = try {
        val cm = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
        cm?.primaryClip?.getItemAt(0)?.coerceToText(this)?.toString().orEmpty()
    } catch (_: Throwable) {
        ""
    }

    private fun startQrScan() {
        try {
            val options = ScanOptions().apply {
                setDesiredBarcodeFormats(ScanOptions.QR_CODE)
                setPrompt("Scan Ultimatool / Multitool Daemon QR")
                setBeepEnabled(false)
                setOrientationLocked(false)
            }
            qrScanLauncher.launch(options)
        } catch (t: Throwable) {
            Toast.makeText(
                this,
                "QR scanner unavailable (${t.message ?: "use Add PC -> Paste URI"})",
                Toast.LENGTH_LONG
            ).show()
        }
    }

    private fun openRemoteChatView(target: DaemonTarget, agent: RemoteAgentSession) {
        daemonHub.selectDaemon(target.id)
        remoteSessionFlow.value = target to agent
        remoteSessionOpenFlow.value = agent.open
        remoteMessagesFlow.value = listOf(
            UiChatMessage(
                role = "system",
                content = "DAEMON · Loading ${agent.nick ?: agent.title} on ${target.name}…"
            )
        )
        lifecycleScope.launch(Dispatchers.IO) {
            val tx = remoteClient.fetchSessionTranscript(target, agent.id, agent.folder)
            if (tx.ok) {
                remoteSessionOpenFlow.value = tx.open
                remoteMessagesFlow.value = tx.messages.ifEmpty {
                    listOf(
                        UiChatMessage(
                            role = "system",
                            content = if (tx.open) {
                                "DAEMON · Connected to open session ${agent.nick ?: agent.title} on ${target.name}"
                            } else {
                                "DAEMON · Session ${agent.nick ?: agent.title} is closed on ${target.name}. Tap Open to launch it there."
                            }
                        )
                    )
                }
            }
        }
    }

    private fun triggerOpenRemote(target: DaemonTarget, agent: RemoteAgentSession) {
        lifecycleScope.launch(Dispatchers.IO) {
            remoteMessagesFlow.value = remoteMessagesFlow.value + UiChatMessage(
                role = "system",
                content = "DAEMON · Opening ${agent.nick ?: agent.title} on ${target.name}…"
            )
            val res = remoteClient.openRemoteConversation(target, agent.id, agent.folder)
            if (!res.ok) {
                remoteMessagesFlow.value = remoteMessagesFlow.value + UiChatMessage(
                    role = "system",
                    content = "DAEMON · Could not open on ${target.name}: ${res.error}",
                    isError = true
                )
                return@launch
            }
            // Wait up to 8s for the remote machine's window to register with its daemon
            repeat(8) {
                delay(1_000)
                val tx = remoteClient.fetchSessionTranscript(target, agent.id, agent.folder)
                if (tx.ok && tx.open) {
                    remoteSessionOpenFlow.value = true
                    if (tx.messages.isNotEmpty()) remoteMessagesFlow.value = tx.messages
                    refreshRemoteDaemon(target)
                    return@launch
                }
            }
            refreshRemoteDaemon(target)
        }
    }

    private fun startRemotePollingLoop() {
        lifecycleScope.launch(Dispatchers.IO) {
            while (isActive) {
                // 1. Poll live transcript of the active remote conversation (if any)
                val active = remoteSessionFlow.value
                if (active != null) {
                    val (target, agent) = active
                    val tx = remoteClient.fetchSessionTranscript(target, agent.id, agent.folder)
                    if (tx.ok) {
                        remoteSessionOpenFlow.value = tx.open
                        if (tx.messages.isNotEmpty()) {
                            remoteMessagesFlow.value = tx.messages
                        }
                    }
                }
                // 2. Poll daemon-to-Android pipeline/plan/debug callback notifications across connected PCs
                for (d in daemonHub.daemons.value.filter { !it.isLocal && it.connected }) {
                    val after = daemonEventSeqs[d.id] ?: 0L
                    val polled = remoteClient.pollMobileEvents(d, mobileClientId, after)
                    if (polled.ok) {
                        daemonEventSeqs[d.id] = polled.latestSeq
                        for (ev in polled.events) {
                            notifier.notify("${d.name} · ${ev.title}", ev.body)
                        }
                    }
                }
                delay(4_000)
            }
        }
    }

    private fun queryDisplayName(uri: Uri): String? = runCatching {
        contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) c.getString(0) else null
        }
    }.getOrNull()

    private suspend fun stageAttachmentsIntoLinux(attachments: List<StagedAttachment>): List<String> {
        if (attachments.isEmpty()) return emptyList()
        val baseUrl = distroServer.guestHostBaseUrl()
        val guestPaths = mutableListOf<String>()
        for (att in attachments) {
            val safe = att.name.replace(Regex("[^A-Za-z0-9._-]"), "_").ifBlank { "attachment" }
            val guestPath = "/home/user/workspace/attachments/$safe"
            val persistLeaf = "att-${System.nanoTime()}-$safe"
            val persistFile = distroServer.persistFile(persistLeaf)
            runCatching {
                persistFile.parentFile?.mkdirs()
                att.hostFile.copyTo(persistFile, overwrite = true)
                val url = "$baseUrl/persist/$persistLeaf"
                val ok = linuxBridge.exec(
                    "mkdir -p /home/user/workspace/attachments && curl -fsS ${LinuxToolExecutor.shellQuote(url)} -o ${LinuxToolExecutor.shellQuote(guestPath)}",
                    timeoutMs = 30_000L
                ).isSuccess
                if (ok) guestPaths.add(guestPath)
            }
            runCatching { persistFile.delete() }
        }
        return guestPaths
    }

    private fun handleSendMessage(text: String) {
        val attachments = pendingAttachmentsFlow.value
        if (attachments.isNotEmpty()) {
            pendingAttachmentsFlow.value = emptyList()
            lifecycleScope.launch(Dispatchers.IO) {
                val paths = stageAttachmentsIntoLinux(attachments)
                val prefix = paths.joinToString("\n") { "[attached: $it]" }
                val combined = listOf(prefix, text.trim()).filter { it.isNotBlank() }.joinToString("\n\n")
                if (combined.isNotBlank()) {
                    runOnUiThread { dispatchPreparedMessage(combined) }
                }
            }
            return
        }
        if (text.isBlank()) return
        dispatchPreparedMessage(text)
    }

    private fun dispatchPreparedMessage(text: String) {
        val remotePair = remoteSessionFlow.value
        if (remotePair != null) {
            val (target, agent) = remotePair
            remoteMessagesFlow.value = remoteMessagesFlow.value + UiChatMessage(role = "user", content = text)
            lifecycleScope.launch(Dispatchers.IO) {
                // Auto-open on owning machine if currently closed (CON-254)
                if (!remoteSessionOpenFlow.value) {
                    val openRes = remoteClient.openRemoteConversation(target, agent.id, agent.folder)
                    if (openRes.ok) {
                        repeat(8) {
                            delay(1_000)
                            val tx = remoteClient.fetchSessionTranscript(target, agent.id, agent.folder)
                            if (tx.ok && tx.open) {
                                remoteSessionOpenFlow.value = true
                                return@repeat
                            }
                        }
                    }
                }
                val res = remoteClient.deliverUserMessage(target, agent.id, text)
                if (!res.ok) {
                    remoteMessagesFlow.value = remoteMessagesFlow.value + UiChatMessage(
                        role = "system",
                        content = "DAEMON · Failed to deliver: ${res.error}",
                        isError = true
                    )
                }
            }
            return
        }

        val currentSettings = settingsStore.settings.value
        if (rustBridgeStatusFlow.value.isReady) {
            handleSendViaRustBridge(text, currentSettings)
            return
        }
        // In Debian 13, ensure Rust daemon (`multitool bridge serve`) starts before sending
        // so messages NEVER silently bypass Multitool hooks, MCP tools, and journal!
        if (linuxStateFlow.value.distroId == "debian") {
            rustRunningFlow.value = true
            rustStatusTextFlow.value = "Starting Rust daemon…"
            lifecycleScope.launch(Dispatchers.IO) {
                bootRustBackendInDebian()
                if (rustBridgeStatusFlow.value.isReady) {
                    runOnUiThread { handleSendViaRustBridge(text, currentSettings) }
                } else {
                    rustRunningFlow.value = false
                    rustStatusTextFlow.value = ""
                    rustMessagesFlow.value = rustMessagesFlow.value + UiChatMessage(
                        role = "callback",
                        inboundKind = "error",
                        meta = "RUST DAEMON",
                        content = "Rust daemon is still starting (${rustBridgeStatusFlow.value.detail.ifBlank { "offline" }}). Please wait a moment and try again.",
                        isError = true
                    )
                }
            }
            return
        }
        lifecycleScope.launch(Dispatchers.IO) {
            runCatching { LinuxAgentForegroundService.start(this@MainActivity, "Ultimatool Linux agent active") }
            try {
                localEngine.sendUserMessage(
                    text = text,
                    config = currentSettings.toProviderConfig(),
                    approvalPolicy = currentSettings.effectiveApprovalPolicy(),
                    pipelineMode = currentSettings.pipelineMode,
                    enabledTools = currentSettings.enabledTools
                )
                localSessionsFlow.value = localEngine.listSessions()
                if (currentSettings.autoSyncWorkspace && currentSettings.isHookEnabled("workspace-sync")) {
                    workspaceSync.saveWorkspace()
                }
                // Fire native Android notification when Plan Mode / Debug Pipeline / turn completes (CON-254)
                val lastReply = localEngine.state.value.messages.lastOrNull { it.role == "assistant" }?.content
                if (!lastReply.isNullOrBlank() && currentSettings.pipelineMode != HarnessPipelineMode.NORMAL) {
                    notifier.notify("Ultimatool · ${currentSettings.pipelineMode.label} Complete", lastReply)
                }
            } finally {
                runCatching { LinuxAgentForegroundService.stop(this@MainActivity) }
            }
        }
    }

    private fun refreshRemoteDaemon(target: DaemonTarget) {
        lifecycleScope.launch(Dispatchers.IO) {
            val health = remoteClient.checkHealth(target)
            if (!health.ok) {
                daemonHub.updateRemoteStatus(target.id, connected = false, error = health.error)
                return@launch
            }
            remoteClient.registerMobileClient(target, mobileClientId)
            val sessionsRes = remoteClient.listAllConversations(target)
            if (sessionsRes.isSuccess) {
                daemonHub.updateRemoteStatus(
                    target.id,
                    connected = true,
                    build = health.build,
                    agents = sessionsRes.getOrDefault(emptyList()),
                    error = null
                )
            } else {
                daemonHub.updateRemoteStatus(
                    target.id,
                    connected = true,
                    build = health.build,
                    error = sessionsRes.exceptionOrNull()?.message
                )
            }
        }
    }

    private suspend fun ensureLocalPathsReady() {
        linuxBridge.exec(
            "mkdir -p \"\$HOME/.local/bin\" \"\$HOME/.local/lib\" \"\$HOME/workspace\" && " +
                "(grep -q '\\.local/bin' \"\$HOME/.bashrc\" 2>/dev/null || " +
                "printf '%s\\n' 'export PATH=\"\$HOME/.local/bin:\$PATH\"' >> \"\$HOME/.bashrc\") && " +
                "(grep -q 'NPM_CONFIG_PREFIX' \"\$HOME/.bashrc\" 2>/dev/null || " +
                "printf '%s\\n' 'export NPM_CONFIG_PREFIX=\"\$HOME/.local\"' >> \"\$HOME/.bashrc\")",
            timeoutMs = 10_000L
        )
    }

    private suspend fun linkBundledNodeIfPresent() {
        // agy's installer bundles modern node/npm into ~/.local/share/node/v*/bin — symlink them into ~/.local/bin
        // so claude, codex, opencode, and gemini install cleanly without waiting for slow apt-get nodejs/npm.
        linuxBridge.exec(
            "for d in \"\$HOME/.local/share/node\"/*/bin; do " +
                "if [ -x \"\$d/node\" ] && [ -x \"\$d/npm\" ]; then " +
                "ln -sf \"\$d/node\" \"\$HOME/.local/bin/node\"; " +
                "ln -sf \"\$d/npm\" \"\$HOME/.local/bin/npm\"; " +
                "[ -x \"\$d/npx\" ] && ln -sf \"\$d/npx\" \"\$HOME/.local/bin/npx\"; " +
                "break; fi; done",
            timeoutMs = 6_000L
        )
    }

    private suspend fun provisionBasePackages(distroId: String) {
        synchronized(lastProvisionedDistroLock) {
            if (lastProvisionedDistro == distroId) return
            lastProvisionedDistro = distroId
        }
        val checkCmd = "export PATH=\"\$HOME/.local/bin:\$PATH\"; " +
            "command -v bash >/dev/null 2>&1 && command -v curl >/dev/null 2>&1 && " +
            "command -v git >/dev/null 2>&1 && command -v python3 >/dev/null 2>&1 && " +
            "command -v jq >/dev/null 2>&1"
        val alreadyReady = linuxBridge.exec(checkCmd, timeoutMs = 8_000L).isSuccess
        if (!alreadyReady) {
            downloadNoticeFlow.value = "Installing base packages…"
            val installCmd = if (distroId == "debian") {
                "export DEBIAN_FRONTEND=noninteractive; " +
                    "sudo apt-get update -qq && " +
                    "sudo apt-get install -y -qq --no-install-recommends " +
                    "bash curl wget git ca-certificates python3 jq unzip >/dev/null 2>&1 || true"
            } else {
                "apk add --no-cache bash curl wget git ca-certificates python3 jq unzip >/dev/null 2>&1 || true"
            }
            linuxBridge.exec(installCmd, timeoutMs = 180_000L)
        }
        ensureLocalPathsReady()
        downloadNoticeFlow.value = null
    }

    private fun cliProvisionMarkerFile(): File = File(File(filesDir, "persist"), "cli-provisioned-v1.flag")

    private val ext4PersistentDiskActive = java.util.concurrent.atomic.AtomicBoolean(false)

    private suspend fun initializePersistentStorage() {
        val hasExt4Data = linuxBridge.exec(
            "grep -qE ' /data (ext4|ext2|ext3) ' /proc/mounts 2>/dev/null || mountpoint -q /data 2>/dev/null",
            timeoutMs = 6_000L
        ).isSuccess
        ext4PersistentDiskActive.set(hasExt4Data)
        if (hasExt4Data) {
            val alreadyMigrated = linuxBridge.exec(
                "[ -f \"\$HOME/.ultimatool-ext4-migrated-v1\" ]",
                timeoutMs = 5_000L
            ).isSuccess
            if (!alreadyMigrated) {
                val persistDir = File(filesDir, "persist")
                val hasLegacyFiles = persistDir.isDirectory &&
                    (persistDir.listFiles()?.any { it.isFile && it.length() > 0L } == true)
                if (hasLegacyFiles) {
                    cliProvisioningStatusFlow.value = "Migrating workspace to persistent ext4 disk…"
                    workspaceSync.restoreWorkspace()
                }
                linuxBridge.exec(
                    "mkdir -p \"\$HOME/workspace\" && touch \"\$HOME/.ultimatool-ext4-migrated-v1\"",
                    timeoutMs = 6_000L
                )
                linuxBridge.syncDisk()
            }
            cliProvisioningStatusFlow.value = null
            android.util.Log.i("UltimatoolDisk", "Native ext4 kwdata active (migrated=$alreadyMigrated)")
            return
        }
        // Fallback for ephemeral boot without persistent data disk
        cliProvisioningStatusFlow.value = "Restoring persisted workspace & CLIs…"
        workspaceSync.restoreWorkspace()
    }

    private suspend fun persistNow() {
        if (ext4PersistentDiskActive.get()) {
            linuxBridge.syncDisk()
        } else {
            runCatching { workspaceSync.saveWorkspace() }
        }
    }

    private suspend fun provisionProviderClis(distroId: String) {
        if (distroId != "debian") return
        val marker = cliProvisionMarkerFile()
        val hasPersistedAgy = File(File(filesDir, "persist"), "agy-bin").let { it.isFile && it.length() > 1_000_000L }
        val hasAgyOnDisk = ext4PersistentDiskActive.get() && linuxBridge.exec(
            "export PATH=\"\$HOME/.local/bin:\$PATH\"; command -v agy >/dev/null 2>&1",
            timeoutMs = 5_000L
        ).isSuccess
        // Never re-run slow network CLI installers once agy is already persisted on ext4 or device storage
        if (hasAgyOnDisk || hasPersistedAgy) {
            if (!marker.isFile) {
                runCatching {
                    marker.parentFile?.mkdirs()
                    marker.writeText("provisioned:${System.currentTimeMillis()}", Charsets.UTF_8)
                }
            }
            cliProvisioningProviderIdFlow.value = null
            cliProvisioningStatusFlow.value = null
            downloadNoticeFlow.value = null
            return
        }
        val providers = ProviderKind.LINUX_DELEGATES.filter {
            !it.cliBinary.isNullOrBlank() && !it.installCommand.isNullOrBlank()
        }
        var installedAny = false
        var npmReady = false
        linkBundledNodeIfPresent()
        for ((idx, provider) in providers.withIndex()) {
            val bin = provider.cliBinary ?: continue
            val installCmd = provider.installCommand ?: continue
            val exists = linuxBridge.exec(
                "export PATH=\"\$HOME/.local/bin:\$PATH\"; command -v $bin >/dev/null 2>&1",
                timeoutMs = 6_000L
            ).isSuccess
            if (exists) {
                if (provider == ProviderKind.AGY) {
                    linkBundledNodeIfPresent()
                }
                continue
            }
            val stepLabel = "Installing ${provider.label} (${idx + 1}/${providers.size})…"
            cliProvisioningProviderIdFlow.value = provider.id
            cliProvisioningStatusFlow.value = stepLabel
            downloadNoticeFlow.value = stepLabel
            cliProvisioningInProgress.set(true)
            try {
                // Ensure npm is available before running npm-based provider installs
                if (installCmd.contains("npm ") && !npmReady) {
                    linkBundledNodeIfPresent()
                    npmReady = linuxBridge.exec(
                        "export PATH=\"\$HOME/.local/bin:\$PATH\"; command -v npm >/dev/null 2>&1",
                        timeoutMs = 6_000L
                    ).isSuccess
                    if (!npmReady) {
                        cliProvisioningStatusFlow.value = "Installing Node.js v22 runtime for ${provider.label}…"
                        downloadNoticeFlow.value = "Installing Node.js v22…"
                        npmReady = workspaceSync.ensureNodeRuntimeInstalled()
                    }
                    if (!npmReady) {
                        cliProvisioningStatusFlow.value = "Installing Node.js & npm via apt for ${provider.label}…"
                        linuxBridge.exec(
                            "export DEBIAN_FRONTEND=noninteractive; " +
                                "sudo apt-get update -qq >> /tmp/cli-install.log 2>&1 && " +
                                "sudo apt-get install -y -qq --no-install-recommends nodejs npm >> /tmp/cli-install.log 2>&1 || true",
                            timeoutMs = 240_000L
                        )
                        npmReady = linuxBridge.exec(
                            "export PATH=\"\$HOME/.local/bin:\$PATH\"; command -v npm >/dev/null 2>&1",
                            timeoutMs = 6_000L
                        ).isSuccess
                    }
                }
                val runCmd =
                    "export PATH=\"\$HOME/.local/bin:\$PATH\" NPM_CONFIG_PREFIX=\"\$HOME/.local\"; " +
                        "printf '\\n=== [%s] ===\\n' '${provider.id}' >> /tmp/cli-install.log; " +
                        "($installCmd) >> /tmp/cli-install.log 2>&1 || " +
                        "(sleep 2 && ($installCmd) >> /tmp/cli-install.log 2>&1) || true"
                linuxBridge.exec(runCmd, timeoutMs = 240_000L)
                if (provider == ProviderKind.AGY) {
                    linkBundledNodeIfPresent()
                }
            } finally {
                cliProvisioningInProgress.set(false)
            }
            val nowExists = linuxBridge.exec(
                "export PATH=\"\$HOME/.local/bin:\$PATH\"; command -v $bin >/dev/null 2>&1",
                timeoutMs = 6_000L
            ).isSuccess
            android.util.Log.i("UltimatoolCli", "provision ${provider.id} bin=$bin installed=$nowExists")
            if (nowExists) {
                installedAny = true
                if (provider == ProviderKind.AGY) {
                    // Persist immediately after agy + bundled node so even an early restart keeps them
                    if (ext4PersistentDiskActive.get()) linuxBridge.syncDisk() else workspaceSync.saveHomeBinaries()
                }
                if (provider == settingsStore.settings.value.providerKind) {
                    refreshAdapterAuthStatus(provider)
                }
            }
        }
        cliProvisioningProviderIdFlow.value = null
        cliProvisioningStatusFlow.value = null
        downloadNoticeFlow.value = null
        runCatching {
            marker.parentFile?.mkdirs()
            marker.writeText("provisioned:${System.currentTimeMillis()}", Charsets.UTF_8)
        }
        if (installedAny) {
            if (ext4PersistentDiskActive.get()) linuxBridge.syncDisk() else workspaceSync.saveHomeBinaries()
            refreshRustBackendState()
        }
    }

    private fun runCommandInTerminalEnsuringDistro(cmd: String) {
        val needsGlibc = cmd.contains("antigravity.google") ||
            cmd.contains("agy ") ||
            cmd.contains("npm ") ||
            cmd.contains("claude") ||
            cmd.contains("codex")
        if (!needsGlibc || linuxStateFlow.value.distroId == "debian") {
            linuxBridge.sendTerminalInput("$cmd\r")
            return
        }
        // Automatically switch to Debian 13 (glibc) before running glibc-only CLIs like agy
        lifecycleScope.launch(Dispatchers.IO) {
            bootDebianWithDownload()
            repeat(90) {
                delay(1_000)
                val st = linuxStateFlow.value
                if (st.distroId == "debian" && st.status == "running") {
                    provisionBasePackages("debian")
                    linuxBridge.sendTerminalInput("$cmd\r")
                    return@launch
                }
            }
        }
    }

    private fun bootDebianWithDownload() {
        val debian = DistroCatalog.DEBIAN
        val targetFile = File(File(filesDir, "distros"), debian.fileName ?: "debian.erofs")
        if (targetFile.isFile && targetFile.length() > 1_000_000L) {
            linuxBridge.bootDistro("debian", distroServer.distroUrl(targetFile.name), debian.displayName)
            return
        }
        lifecycleScope.launch(Dispatchers.IO) {
            downloadNoticeFlow.value = "Downloading Debian 13 (78 MB)…"
            val res = runCatching {
                downloadManager.download(debian) { p ->
                    downloadNoticeFlow.value = when (p.stage.name) {
                        "VERIFYING" -> "Verifying Debian SHA-256…"
                        "FINALIZING" -> "Finalizing Debian 13…"
                        else -> "Debian ${p.percent}%"
                    }
                }
            }
            if (res.isSuccess) {
                downloadNoticeFlow.value = "Booting Debian 13…"
                linuxBridge.bootDistro("debian", distroServer.distroUrl(targetFile.name), debian.displayName)
                downloadNoticeFlow.value = null
            } else {
                val errMsg = res.exceptionOrNull()?.message?.take(40) ?: "network error"
                downloadNoticeFlow.value = "Debian failed: $errMsg"
            }
        }
    }

    private fun ensureBundledAlpine(distrosDir: File) {
        val outFile = File(distrosDir, "alpine.erofs")
        if (outFile.isFile && outFile.length() > 100_000L) return
        runCatching {
            assets.open("distros/alpine.erofs").use { input ->
                outFile.outputStream().use { output -> input.copyTo(output) }
            }
        }
    }

    private suspend fun bootRustBackendInDebian() {
        val status = rustBridge.ensureBridgeRunning { st ->
            rustBridgeStatusFlow.value = st
            downloadNoticeFlow.value = if (st.isReady) null else st.detail.ifBlank { null }
        }
        if (status.isReady) {
            rustEventSeq = 0L
            refreshRustBackendState()
        }
    }

    private suspend fun refreshRustBackendState() {
        rustBridge.projectSessions().onSuccess { sessions ->
            if (sessions.isNotEmpty()) {
                localSessionsFlow.value = sessions
                // On cold start, automatically reopen the most recent persisted conversation if none selected yet
                if (rustSessionIdFlow.value == null && rustMessagesFlow.value.isEmpty() && !rustRunningFlow.value) {
                    val latest = sessions.first()
                    rustSessionIdFlow.value = latest.id
                    rustBridge.projectSessionMessages(latest.id).onSuccess { msgs ->
                        if (msgs.isNotEmpty() && rustSessionIdFlow.value == latest.id) {
                            rustMessagesFlow.value = msgs
                            preloadMapPreviews(msgs)
                        }
                    }
                }
            }
        }
        rustBridge.authorizedModels().onSuccess { rustAuthorizedAdaptersFlow.value = it }
        rustBridge.hooksList().onSuccess { rustHooksFlow.value = it }
        rustBridge.protocolsList().onSuccess { rustProtocolsFlow.value = it }
        rustBridge.journalBrowse().onSuccess { rustJournalFlow.value = it }
        rustBridge.graphSnapshot().onSuccess { rustGraphFlow.value = it }
        rustBridge.settingsSnapshotParsed().onSuccess { rustSettingsSnapshotFlow.value = it }
        rustBridge.routerRules().onSuccess { rustRouterRulesFlow.value = it }
        rustBridge.projectCallbacksList(activeRustTabId).onSuccess { rustProjectCallbacksFlow.value = it }
        rustBridge.dashboardTunnelAction("status").onSuccess { rustTunnelStateFlow.value = it }
    }

    private fun syncSettingsToRustBackend(s: dev.ultimatool.android.ui.AppSettings) {
        if (!rustBridgeStatusFlow.value.isReady) return
        lifecycleScope.launch(Dispatchers.IO) {
            val patch = JSONObject()
                .put("provider", mapProviderToRustAdapter(s.providerKind))
                .put("model", s.model)
                .put("prompt_load", s.promptLoad)
                .put("zero_trust_mode", s.zeroTrustMode.id)
                .put("zero_trust_on_danger", s.zeroTrustOnDanger.id)
            rustBridge.saveSettingsDefaults(patch)
            if (s.apiKey.isNotBlank() && !s.providerKind.isLinuxDelegate) {
                rustBridge.saveProviderApiKey(mapProviderToRustAdapter(s.providerKind), s.apiKey)
            }
        }
    }

    private fun mapProviderToRustAdapter(kind: ProviderKind): String = when (kind) {
        ProviderKind.AGY -> "agy"
        ProviderKind.CLAUDE_CODE -> "claude-code"
        ProviderKind.CODEX -> "codex"
        ProviderKind.OPENCODE -> "opencode"
        ProviderKind.OLLAMA -> "ollama"
        ProviderKind.ANTHROPIC -> "anthropic"
        ProviderKind.OPENAI -> "openai"
        ProviderKind.GEMINI, ProviderKind.GEMINI_CLI -> "gemini"
        ProviderKind.OPENROUTER -> "openrouter"
        ProviderKind.DEEPSEEK -> "deepseek"
        ProviderKind.CUSTOM_OPENAI -> "openai"
    }

    private fun handleStopRustChat() {
        val tab = activeRustTabId
        rustPollJob?.cancel()
        rustPollJob = null
        rustRunningFlow.value = false
        rustStatusTextFlow.value = ""
        rustPendingApprovalFlow.value = null
        rustPendingAskFlow.value = null
        lifecycleScope.launch(Dispatchers.IO) {
            runCatching { rustBridge.chatStop(tab) }
            runCatching { LinuxAgentForegroundService.stop(this@MainActivity) }
        }
    }

    private fun preloadMapPreviews(msgs: List<UiChatMessage>) {
        val mapIds = msgs.mapNotNull { it.mapId }.distinct()
        if (mapIds.isEmpty()) return
        lifecycleScope.launch(Dispatchers.IO) {
            val updated = rustMapPreviewsFlow.value.toMutableMap()
            for (mid in mapIds) {
                rustBridge.projectMapPreview(mid).onSuccess { preview ->
                    updated[mid] = preview
                    if (preview.kind == "flowchart") {
                        rustActivePlanFlow.value = preview
                    }
                }
            }
            rustMapPreviewsFlow.value = updated
        }
    }

    private fun handleSendViaRustBridge(text: String, settings: dev.ultimatool.android.ui.AppSettings) {
        val tabId = activeRustTabId
        val initialWithUser = rustMessagesFlow.value + UiChatMessage(role = "user", content = text)
        rustMessagesFlow.value = initialWithUser
        rustRunningFlow.value = true
        rustPendingApprovalFlow.value = null
        rustPendingAskFlow.value = null
        rustStatusTextFlow.value = "Sending to ${settings.providerKind.id}…"
        rustPollJob?.cancel()
        rustPollJob = lifecycleScope.launch(Dispatchers.IO) {
            runCatching { LinuxAgentForegroundService.start(this@MainActivity, "Ultimatool Rust daemon active") }
            try {
                // Advance event cursor to current head before dispatching if uninitialized
                if (rustEventSeq == 0L) {
                    rustBridge.chatPollEvents(0L).onSuccess { head ->
                        rustEventSeq = head.latestSeq
                    }
                }
                val sendRes = rustBridge.chatSend(
                    tabId = tabId,
                    text = text,
                    sessionId = rustSessionIdFlow.value,
                    adapter = mapProviderToRustAdapter(settings.providerKind),
                    model = settings.model,
                    mode = settings.pipelineMode.id.takeIf { it != "normal" }
                )
                if (sendRes.isFailure) {
                    val err = sendRes.exceptionOrNull()?.message ?: "Rust bridge error"
                    rustMessagesFlow.value = rustMessagesFlow.value + UiChatMessage(
                        role = "callback",
                        inboundKind = "error",
                        meta = "ERROR",
                        content = "Rust backend error: $err",
                        isError = true
                    )
                    return@launch
                }
                sendRes.getOrNull()?.optString("session_id", "")?.takeIf { it.isNotBlank() }?.let {
                    rustSessionIdFlow.value = it
                }
                rustStatusTextFlow.value = "Waiting for ${settings.providerKind.id}…"

                val reducer = RustChatEventProcessor(tabId = tabId, initialMessages = initialWithUser)
                var lastMapIdLoaded: Long? = null
                var idleTicks = 0
                while (isActive && !reducer.finished && idleTicks < 480) {
                    delay(60)
                    val poll = rustBridge.chatPollEvents(rustEventSeq, waitMs = 350L).getOrNull()
                    if (poll == null) {
                        idleTicks++
                        continue
                    }
                    rustEventSeq = poll.latestSeq
                    if (poll.events.isEmpty()) {
                        idleTicks++
                        // Lightweight fallback every ~2s if event stream is quiet: sync live transcript
                        if (idleTicks % 5 == 0) {
                            rustSessionIdFlow.value?.let { sid ->
                                rustBridge.projectSessionMessages(sid).onSuccess { liveMsgs ->
                                    if (liveMsgs.size > rustMessagesFlow.value.size ||
                                        (liveMsgs.lastOrNull()?.content?.length ?: 0) > (rustMessagesFlow.value.lastOrNull()?.content?.length ?: 0) ||
                                        (liveMsgs.lastOrNull()?.thinking?.length ?: 0) > (rustMessagesFlow.value.lastOrNull()?.thinking?.length ?: 0)
                                    ) {
                                        rustMessagesFlow.value = liveMsgs
                                    }
                                }
                            }
                        }
                        continue
                    }
                    idleTicks = 0
                    var changed = false
                    for (ev in poll.events) {
                        if (reducer.apply(ev)) {
                            changed = true
                        }
                    }
                    if (changed) {
                        val nextMsgs = reducer.messages()
                        rustMessagesFlow.value = nextMsgs
                        if (reducer.statusText.isNotBlank()) {
                            rustStatusTextFlow.value = reducer.statusText
                        }
                        rustPendingAskFlow.value = reducer.pendingAsk
                        val activeMid = reducer.activeMapId
                        if (activeMid != null && activeMid != lastMapIdLoaded) {
                            lastMapIdLoaded = activeMid
                            preloadMapPreviews(nextMsgs)
                        }
                    }
                }
                rustSessionIdFlow.value?.let { sid ->
                    rustBridge.projectSessionMessages(sid).onSuccess { msgs ->
                        if (msgs.isNotEmpty()) {
                            rustMessagesFlow.value = msgs
                            preloadMapPreviews(msgs)
                        }
                    }
                }
                refreshRustBackendState()
                if (settings.autoSyncWorkspace) {
                    persistNow()
                }
            } finally {
                if (activeRustTabId == tabId) {
                    rustRunningFlow.value = false
                    rustStatusTextFlow.value = ""
                    rustPendingAskFlow.value = null
                }
                runCatching { LinuxAgentForegroundService.stop(this@MainActivity) }
            }
        }
    }

    private fun refreshAdapterAuthStatus(kind: dev.ultimatool.android.agent.ProviderKind) {
        if (!kind.isLinuxDelegate) {
            adapterAuthFlow.value = null
            return
        }
        val prev = adapterAuthFlow.value?.takeIf { it.providerId == kind.id }
        adapterAuthFlow.value = (prev ?: AdapterAuthStatus(providerId = kind.id)).copy(checking = true)
        lifecycleScope.launch(Dispatchers.IO) {
            // Fast binary existence check first (<200ms) so slow `agy login --status` / `agy usage`
            // timeouts inside Wasm NEVER falsely revert an installed CLI to "Not installed".
            val fastInstalled = runCatching {
                kotlinx.coroutines.withTimeoutOrNull(6_000L) {
                    delegateClient.isAdapterInstalled(kind)
                }
            }.getOrNull() ?: (prev?.installed == true)

            if (fastInstalled) {
                adapterAuthFlow.value = (prev ?: AdapterAuthStatus(providerId = kind.id))
                    .copy(installed = true, checking = true)
            }

            val probed = runCatching {
                kotlinx.coroutines.withTimeoutOrNull(35_000L) {
                    delegateClient.probeAdapterAuth(kind)
                }
            }.getOrNull() ?: AdapterAuthStatus(
                providerId = kind.id,
                installed = fastInstalled,
                signedIn = prev?.signedIn == true,
                accountSummary = prev?.accountSummary,
                quotaSummary = prev?.quotaSummary,
                checking = false
            )
            val merged = probed.copy(
                installed = probed.installed || fastInstalled,
                checking = false
            )
            adapterAuthFlow.value = merged
            if ((merged.installed || merged.signedIn) && settingsStore.settings.value.autoSyncWorkspace) {
                persistNow()
            }
        }
    }

    private fun startAutoWorkspaceSaveLoop() {
        lifecycleScope.launch(Dispatchers.IO) {
            var tick = 0
            while (isActive) {
                delay(15_000)
                if (linuxStateFlow.value.status == "running" &&
                    settingsStore.settings.value.autoSyncWorkspace &&
                    !rustRunningFlow.value
                ) {
                    tick++
                    if (ext4PersistentDiskActive.get()) {
                        // Native ext4 disk: lightweight kernel.sync() flush every 30s when idle (zero tar CPU!)
                        if (tick % 2 == 0) {
                            linuxBridge.syncDisk()
                        }
                    } else {
                        runCatching { workspaceSync.saveAuthConfigs() }
                        runCatching { workspaceSync.saveHarnessData() }
                        if (tick % 2 == 0 && !cliProvisioningInProgress.get()) {
                            runCatching { workspaceSync.saveWorkspace() }
                        }
                    }
                }
            }
        }
    }

    override fun onStop() {
        super.onStop()
        if (linuxStateFlow.value.status == "running" && settingsStore.settings.value.autoSyncWorkspace) {
            if (ext4PersistentDiskActive.get()) {
                linuxBridge.syncDisk()
            } else {
                lifecycleScope.launch(Dispatchers.IO) {
                    runCatching { workspaceSync.saveWorkspace() }
                }
            }
        }
    }

    override fun onDestroy() {
        voiceController.destroyRecognizer()
        debugRouter?.stop()
        distroServer.stop()
        webViewRef?.destroy()
        super.onDestroy()
    }
}
