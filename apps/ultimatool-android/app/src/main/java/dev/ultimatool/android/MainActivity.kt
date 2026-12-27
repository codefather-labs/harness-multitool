package dev.ultimatool.android

import android.Manifest
import android.annotation.SuppressLint
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle
import android.view.View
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
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Chat
import androidx.compose.material.icons.filled.Hub
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Terminal
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.lifecycleScope
import androidx.webkit.WebViewAssetLoader
import dev.ultimatool.android.agent.HttpProviderClient
import dev.ultimatool.android.agent.LinuxAgentForegroundService
import dev.ultimatool.android.agent.LinuxToolExecutor
import dev.ultimatool.android.agent.LocalDaemonEngine
import dev.ultimatool.android.agent.UiChatMessage
import dev.ultimatool.android.agent.WorkspaceSyncManager
import dev.ultimatool.android.daemon.DaemonHubRepository
import dev.ultimatool.android.daemon.DaemonTarget
import dev.ultimatool.android.daemon.RemoteAgentSession
import dev.ultimatool.android.daemon.RemoteDaemonClient
import dev.ultimatool.android.debug.DebugCallbackClient
import dev.ultimatool.android.debug.DebugRouter
import dev.ultimatool.android.debug.DebugStatusSnapshot
import dev.ultimatool.android.linux.DistroCatalog
import dev.ultimatool.android.linux.DistroDownloadManager
import dev.ultimatool.android.linux.DistroLocalHttpServer
import dev.ultimatool.android.linux.JsDispatcher
import dev.ultimatool.android.linux.LinuxJavascriptInterface
import dev.ultimatool.android.linux.LinuxKernelBridgeCore
import dev.ultimatool.android.linux.LinuxRuntimeState
import dev.ultimatool.android.ui.ChatScreen
import dev.ultimatool.android.ui.DaemonsScreen
import dev.ultimatool.android.ui.SettingsScreen
import dev.ultimatool.android.ui.SettingsStore
import dev.ultimatool.android.ui.TerminalExtraKeysBar
import dev.ultimatool.android.ui.TerminalTopBar
import dev.ultimatool.android.ui.UltimatoolTheme
import dev.ultimatool.android.voice.VoiceInputController
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import java.io.File

private enum class AppTab(val label: String) {
    CHATS("Chats"),
    TERMINAL("Terminal"),
    DAEMONS("Daemons"),
    SETTINGS("Settings")
}

class MainActivity : ComponentActivity() {
    private lateinit var distroServer: DistroLocalHttpServer
    private lateinit var downloadManager: DistroDownloadManager
    private lateinit var linuxBridge: LinuxKernelBridgeCore
    private lateinit var localEngine: LocalDaemonEngine
    private lateinit var workspaceSync: WorkspaceSyncManager
    private lateinit var daemonHub: DaemonHubRepository
    private lateinit var remoteClient: RemoteDaemonClient
    private lateinit var settingsStore: SettingsStore
    private lateinit var voiceController: VoiceInputController
    private var debugRouter: DebugRouter? = null
    private var webViewRef: WebView? = null

    private val linuxStateFlow = MutableStateFlow(LinuxRuntimeState())
    private val downloadNoticeFlow = MutableStateFlow<String?>(null)
    private val remoteSessionFlow = MutableStateFlow<Pair<DaemonTarget, RemoteAgentSession>?>(null)
    private val remoteMessagesFlow = MutableStateFlow<List<UiChatMessage>>(emptyList())

    private val requestMicPermission = registerForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { granted ->
        if (granted) {
            voiceController.startHoldToSpeak(settingsStore.settings.value.sttLanguage)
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
        daemonHub = DaemonHubRepository(File(filesDir, "daemons.json"))
        remoteClient = RemoteDaemonClient()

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
                    }
                }
            }
        )
        workspaceSync = WorkspaceSyncManager(linuxBridge, File(filesDir, "workspace.tar.gz"))
        localEngine = LocalDaemonEngine(
            llmClient = HttpProviderClient(),
            toolExecutor = LinuxToolExecutor(linuxBridge),
            storageDir = File(filesDir, "sessions")
        )
        voiceController = VoiceInputController(this) { transcribedText ->
            handleSendMessage(transcribedText)
        }

        if (BuildConfig.DEBUG) {
            debugRouter = DebugRouter(
                isDebugBuild = BuildConfig.DEBUG,
                bearerToken = "ultimatool-debug",
                statusProvider = {
                    DebugStatusSnapshot(
                        activeMode = "ultimatool-android",
                        terminalStatus = linuxStateFlow.value.status,
                        vmProfileCount = daemonHub.daemons.value.size,
                        stepDebugEnabled = false,
                        approvedSteps = 0
                    )
                }
            ).also {
                runCatching { it.start() }
            }
            DebugCallbackClient.emitAsync("android:ultimatool-started", "Ultimatool Android MainActivity started")
        }

        val assetLoader = WebViewAssetLoader.Builder()
            .addPathHandler("/assets/", WebViewAssetLoader.AssetsPathHandler(this))
            .build()

        val permanentWebView = WebView(this).apply {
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
            val alpineUrl = Uri.encode(distroServer.distroUrl("alpine.erofs"))
            val netBase = Uri.encode(distroServer.baseUrl())
            loadUrl(
                "https://appassets.androidplatform.net/assets/web-runtime/index.html" +
                    "?distro=$alpineUrl&distroName=Alpine%203.24&netBase=$netBase"
            )
        }
        webViewRef = permanentWebView

        setContent {
            val settings by settingsStore.settings.collectAsState()
            val linuxState by linuxStateFlow.collectAsState()
            val downloadNotice by downloadNoticeFlow.collectAsState()
            val localState by localEngine.state.collectAsState()
            val daemons by daemonHub.daemons.collectAsState()
            val activeDaemonId by daemonHub.activeDaemonId.collectAsState()
            val voiceState by voiceController.state.collectAsState()
            val activeRemote by remoteSessionFlow.collectAsState()
            val remoteMessages by remoteMessagesFlow.collectAsState()
            var activeTab by remember { mutableStateOf(AppTab.CHATS) }

            UltimatoolTheme(darkTheme = settings.darkTheme) {
                Scaffold(
                    bottomBar = {
                        NavigationBar {
                            NavigationBarItem(
                                selected = activeTab == AppTab.CHATS,
                                onClick = { activeTab = AppTab.CHATS },
                                icon = { Icon(Icons.AutoMirrored.Filled.Chat, contentDescription = null) },
                                label = { Text(AppTab.CHATS.label) }
                            )
                            NavigationBarItem(
                                selected = activeTab == AppTab.TERMINAL,
                                onClick = { activeTab = AppTab.TERMINAL },
                                icon = { Icon(Icons.Default.Terminal, contentDescription = null) },
                                label = { Text(AppTab.TERMINAL.label) }
                            )
                            NavigationBarItem(
                                selected = activeTab == AppTab.DAEMONS,
                                onClick = { activeTab = AppTab.DAEMONS },
                                icon = { Icon(Icons.Default.Hub, contentDescription = null) },
                                label = { Text(AppTab.DAEMONS.label) }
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
                                    onBootAlpine = {
                                        linuxBridge.bootDistro(
                                            "alpine",
                                            distroServer.distroUrl("alpine.erofs"),
                                            "Alpine 3.24"
                                        )
                                    },
                                    onBootDebian = { bootDebianWithDownload() },
                                    onInstallDevTools = { linuxBridge.installDevTools("auto") },
                                    onInstallMultitool = { linuxBridge.installMultitool() },
                                    onSaveWorkspace = {
                                        lifecycleScope.launch(Dispatchers.IO) {
                                            val ok = workspaceSync.saveWorkspace()
                                            downloadNoticeFlow.value = if (ok) "Saved /workspace" else "Save failed"
                                        }
                                    }
                                )
                            }
                            AndroidView(
                                factory = { permanentWebView },
                                update = { wv ->
                                    wv.visibility = if (activeTab == AppTab.TERMINAL) View.VISIBLE else View.INVISIBLE
                                },
                                modifier = Modifier.weight(1f)
                            )
                            if (activeTab == AppTab.TERMINAL) {
                                TerminalExtraKeysBar(
                                    onSendSequence = { seq -> linuxBridge.sendTerminalInput(seq) }
                                )
                            }
                        }

                        // Foreground tabs rendered over the invisible Linux WebView
                        when (activeTab) {
                            AppTab.CHATS -> {
                                val remotePair = activeRemote
                                val title = if (remotePair != null) {
                                    "💻 ${remotePair.first.name} · ${remotePair.second.nick ?: remotePair.second.title}"
                                } else {
                                    "📱 Local Linux (${linuxState.distroId})"
                                }
                                val subtitle = if (remotePair != null) {
                                    remotePair.first.baseUrl
                                } else {
                                    "${settings.providerKind.id} · ${settings.model} · Linux ${linuxState.status}"
                                }
                                ChatScreen(
                                    activeTargetLabel = title,
                                    activeSubtitle = subtitle,
                                    messages = if (remotePair != null) remoteMessages else localState.messages,
                                    running = if (remotePair != null) false else localState.running,
                                    statusText = localState.statusText,
                                    pendingApproval = if (remotePair != null) null else localState.pendingApproval,
                                    voiceState = voiceState,
                                    onNewChat = {
                                        remoteSessionFlow.value = null
                                        localEngine.newSession()
                                    },
                                    onSwitchDaemon = { activeTab = AppTab.DAEMONS },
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
                                        daemonHub.selectDaemon(target.id)
                                        remoteSessionFlow.value = target to agent
                                        remoteMessagesFlow.value = listOf(
                                            UiChatMessage(
                                                role = "system",
                                                content = "Connected to remote agent ${agent.nick ?: agent.id} on ${target.name} (${target.baseUrl}). Messages sent here are delivered live."
                                            )
                                        )
                                        activeTab = AppTab.CHATS
                                    }
                                )
                            }
                            AppTab.SETTINGS -> {
                                SettingsScreen(
                                    settings = settings,
                                    onUpdate = { transform -> settingsStore.update(transform) }
                                )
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

    private fun handleSendMessage(text: String) {
        val remotePair = remoteSessionFlow.value
        if (remotePair != null) {
            val (target, agent) = remotePair
            remoteMessagesFlow.value = remoteMessagesFlow.value + UiChatMessage(role = "user", content = text)
            lifecycleScope.launch(Dispatchers.IO) {
                val res = remoteClient.deliverUserMessage(target, agent.id, text)
                val notice = if (res.ok) {
                    "✓ Delivered to ${agent.nick ?: agent.id} on ${target.name}"
                } else {
                    "Failed to deliver: ${res.error}"
                }
                remoteMessagesFlow.value = remoteMessagesFlow.value + UiChatMessage(
                    role = "system",
                    content = notice,
                    isError = !res.ok
                )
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
                    approvalPolicy = currentSettings.approvalPolicy
                )
                workspaceSync.saveWorkspace()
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
            val sessionsRes = remoteClient.listLiveSessions(target)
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

    private fun bootDebianWithDownload() {
        val debian = DistroCatalog.DEBIAN
        val targetFile = File(File(filesDir, "distros"), debian.fileName ?: "debian.erofs")
        if (targetFile.isFile && targetFile.length() > 1_000_000L) {
            linuxBridge.bootDistro("debian", distroServer.distroUrl(targetFile.name), debian.displayName)
            return
        }
        lifecycleScope.launch(Dispatchers.IO) {
            downloadNoticeFlow.value = "Downloading Debian 13…"
            val res = runCatching {
                downloadManager.download(debian) { p ->
                    downloadNoticeFlow.value = "Debian ${p.percent}%"
                }
            }
            if (res.isSuccess) {
                downloadNoticeFlow.value = null
                linuxBridge.bootDistro("debian", distroServer.distroUrl(targetFile.name), debian.displayName)
            } else {
                downloadNoticeFlow.value = "Debian download failed"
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

    override fun onDestroy() {
        voiceController.destroyRecognizer()
        debugRouter?.stop()
        distroServer.stop()
        webViewRef?.destroy()
        super.onDestroy()
    }
}
