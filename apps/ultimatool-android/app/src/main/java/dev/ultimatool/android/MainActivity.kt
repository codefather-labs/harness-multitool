package dev.ultimatool.android

import android.Manifest
import android.annotation.SuppressLint
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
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
import dev.ultimatool.android.agent.UiChatMessage
import dev.ultimatool.android.agent.WorkspaceSyncManager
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
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.io.File
import java.util.concurrent.ConcurrentHashMap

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
    private val chatDraftFlow = MutableStateFlow("")
    private val mobileClientId = "android-${Build.MODEL.replace(" ", "_")}"
    private val daemonEventSeqs = ConcurrentHashMap<String, Long>()
    private var lastProvisionedDistro: String? = null
    private var initialDebianAutoTriggered = false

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
                    lifecycleScope.launch(Dispatchers.IO) {
                        workspaceSync.restoreWorkspace()
                        provisionBasePackages(updated.distroId)
                        refreshAdapterAuthStatus(settingsStore.settings.value.providerKind)
                    }
                } else if (updated.status == "booting") {
                    lastProvisionedDistro = null
                }
            },
            onOpenUrlRequested = { url -> openExternalUrl(url) }
        )
        workspaceSync = WorkspaceSyncManager(linuxBridge, File(filesDir, "workspace.tar.gz"))
        delegateClient = LinuxDelegateClient(linuxBridge)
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
                            activeLocalSessionId = localState.sessionId,
                            daemons = daemons,
                            activeRemoteKey = activeRemote?.let { "${it.first.id}:${it.second.id}" },
                            darkTheme = settings.darkTheme,
                            onNewLocalChat = {
                                remoteSessionFlow.value = null
                                localEngine.newSession()
                                localSessionsFlow.value = localEngine.listSessions()
                                activeTab = AppTab.CHATS
                                uiScope.launch { drawerState.close() }
                            },
                            onSelectLocalSession = { sessionId ->
                                remoteSessionFlow.value = null
                                localEngine.loadSession(sessionId)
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
                                    val targetLabel = if (remotePair != null) {
                                        "${remotePair.first.name} · ${remotePair.second.nick ?: remotePair.second.title}"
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
                                        messages = if (remotePair != null) remoteMessages else localState.messages,
                                        draftText = draftText,
                                        running = if (remotePair != null) false else localState.running,
                                        statusText = localState.statusText,
                                        remoteClosedHostName = if (remotePair != null && !remoteSessionOpen) remotePair.first.name else null,
                                        onOpenRemoteSession = if (remotePair != null && !remoteSessionOpen) {
                                            { triggerOpenRemote(remotePair.first, remotePair.second) }
                                        } else {
                                            null
                                        },
                                        pendingApproval = if (remotePair != null) null else localState.pendingApproval,
                                        voiceState = voiceState,
                                        onDraftChange = { chatDraftFlow.value = it },
                                        onOpenDrawer = { uiScope.launch { drawerState.open() } },
                                        onToggleTheme = { settingsStore.update { it.copy(darkTheme = !it.darkTheme) } },
                                        onOpenSettings = { activeTab = AppTab.SETTINGS },
                                        onSendText = { text -> handleSendMessage(text) },
                                        onResolveApproval = { allow -> localEngine.resolveApproval(allow) },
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
                                    LaunchedEffect(settings.providerKind, linuxState.status) {
                                        if (settings.providerKind.isLinuxDelegate && linuxState.status == "running") {
                                            refreshAdapterAuthStatus(settings.providerKind)
                                        }
                                    }
                                    SettingsScreen(
                                        settings = settings,
                                        daemons = daemons,
                                        adapterAuth = adapterAuth,
                                        onRefreshAdapterAuth = {
                                            refreshAdapterAuthStatus(settings.providerKind)
                                        },
                                        onOpenDrawer = { uiScope.launch { drawerState.open() } },
                                        onOpenDaemonsHub = { activeTab = AppTab.DAEMONS },
                                        onScanQr = { startQrScan() },
                                        onRunInTerminal = { cmd ->
                                            activeTab = AppTab.TERMINAL
                                            runCommandInTerminalEnsuringDistro(cmd)
                                        },
                                        onUpdate = { transform -> settingsStore.update(transform) }
                                    )
                                }
                                AppTab.WORKSPACE -> {
                                    val scopeId = activeRemote?.let { "${it.first.id}:${it.second.id}" }
                                        ?: "local:${localState.sessionId}"
                                    val scopeLabel = activeRemote?.let {
                                        "${it.first.name} · ${it.second.nick ?: it.second.title}"
                                    } ?: run {
                                        val title = localSessions.firstOrNull { it.id == localState.sessionId }?.title
                                            ?: localState.sessionId
                                        "Local Linux · $title"
                                    }
                                    HarnessWorkspaceScreen(
                                        scopeLabel = scopeLabel,
                                        entries = journalEntries.filter { it.scopeId == scopeId },
                                        knowledgeNodes = knowledgeNodes.filter { it.scopeId == scopeId },
                                        flowchartSteps = flowchartSteps.filter { it.scopeId == scopeId },
                                        darkTheme = settings.darkTheme,
                                        showDotGrid = settings.showDotGrid,
                                        onOpenDrawer = { uiScope.launch { drawerState.open() } },
                                        onAddJournalEntry = { cat, body, flags ->
                                            journalStore.add(cat, body, flags, scopeId = scopeId)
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

    private fun handleSendMessage(text: String) {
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

    private suspend fun provisionBasePackages(distroId: String) {
        if (lastProvisionedDistro == distroId) return
        lastProvisionedDistro = distroId
        val checkCmd = if (distroId == "debian") {
            "command -v bash >/dev/null 2>&1 && command -v curl >/dev/null 2>&1 && " +
                "command -v git >/dev/null 2>&1 && command -v python3 >/dev/null 2>&1 && " +
                "command -v node >/dev/null 2>&1 && command -v npm >/dev/null 2>&1"
        } else {
            "command -v bash >/dev/null 2>&1 && command -v curl >/dev/null 2>&1 && " +
                "command -v git >/dev/null 2>&1 && command -v python3 >/dev/null 2>&1"
        }
        val alreadyReady = linuxBridge.exec(checkCmd, timeoutMs = 8_000L).isSuccess
        if (!alreadyReady) {
            downloadNoticeFlow.value = "Installing base packages…"
            val installCmd = if (distroId == "debian") {
                "export DEBIAN_FRONTEND=noninteractive; " +
                    "apt-get update -qq && " +
                    "apt-get install -y -qq --no-install-recommends " +
                    "bash curl wget git ca-certificates python3 nodejs npm jq unzip >/dev/null 2>&1 || true"
            } else {
                "apk add --no-cache bash curl wget git ca-certificates python3 jq unzip >/dev/null 2>&1 || true"
            }
            linuxBridge.exec(installCmd, timeoutMs = 180_000L)
        }
        // Ensure ~/.local/bin (agy, user CLIs) is always in PATH
        linuxBridge.exec(
            "mkdir -p /etc/profile.d \"\$HOME/.local/bin\" && " +
                "printf '%s\\n' 'export PATH=\"\$HOME/.local/bin:\$PATH\"' > /etc/profile.d/ultimatool.sh && " +
                "grep -q '\\.local/bin' \"\$HOME/.bashrc\" 2>/dev/null || " +
                "printf '%s\\n' 'export PATH=\"\$HOME/.local/bin:\$PATH\"' >> \"\$HOME/.bashrc\"",
            timeoutMs = 10_000L
        )
        downloadNoticeFlow.value = null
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

    private fun refreshAdapterAuthStatus(kind: dev.ultimatool.android.agent.ProviderKind) {
        if (!kind.isLinuxDelegate) {
            adapterAuthFlow.value = null
            return
        }
        adapterAuthFlow.value = AdapterAuthStatus(providerId = kind.id, checking = true)
        lifecycleScope.launch(Dispatchers.IO) {
            val probed = runCatching { delegateClient.probeAdapterAuth(kind) }
                .getOrElse { AdapterAuthStatus(providerId = kind.id, installed = false, signedIn = false) }
            adapterAuthFlow.value = probed
        }
    }

    private fun startAutoWorkspaceSaveLoop() {
        lifecycleScope.launch(Dispatchers.IO) {
            while (isActive) {
                delay(45_000)
                if (linuxStateFlow.value.status == "running" && settingsStore.settings.value.autoSyncWorkspace) {
                    runCatching { workspaceSync.saveWorkspace() }
                }
            }
        }
    }

    override fun onStop() {
        super.onStop()
        if (linuxStateFlow.value.status == "running" && settingsStore.settings.value.autoSyncWorkspace) {
            lifecycleScope.launch(Dispatchers.IO) {
                runCatching { workspaceSync.saveWorkspace() }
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
