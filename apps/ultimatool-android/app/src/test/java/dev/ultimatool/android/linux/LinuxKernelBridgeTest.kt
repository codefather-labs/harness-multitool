package dev.ultimatool.android.linux

import kotlinx.coroutines.async
import kotlinx.coroutines.test.runTest
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LinuxKernelBridgeTest {
    @Test
    fun execDispatchesJsAndCompletesOnCallback() = runTest {
        val dispatched = mutableListOf<String>()
        lateinit var bridge: LinuxKernelBridgeCore
        bridge = LinuxKernelBridgeCore(
            dispatcher = object : JsDispatcher {
                override fun evaluateJs(script: String) {
                    dispatched.add(script)
                    // Extract reqId from window.ultimatoolLinux.exec("exec-...", ...)
                    val match = Regex("""exec\("([^"]+)"""").find(script)
                    val reqId = match?.groupValues?.get(1) ?: error("reqId not found in $script")
                    val payload = JSONObject()
                        .put("reqId", reqId)
                        .put("stdout", "Linux 7.3.0 aarch64\n")
                        .put("stderr", "")
                        .put("exitCode", 0)
                        .put("error", JSONObject.NULL)
                        .toString()
                    bridge.onExecResult(payload)
                }
            },
            callbackEmitter = { _, _ -> }
        )

        val result = bridge.exec("uname -a", timeoutMs = 5_000L)
        assertTrue(result.isSuccess)
        assertEquals("Linux 7.3.0 aarch64\n", result.stdout)
        assertEquals(0, result.exitCode)
        assertEquals(1, dispatched.size)
        assertTrue(dispatched[0].contains("window.ultimatoolLinux.exec("))
    }

    @Test
    fun execSurfacesNonZeroExitCodeAndStderr() = runTest {
        lateinit var bridge: LinuxKernelBridgeCore
        bridge = LinuxKernelBridgeCore(
            dispatcher = object : JsDispatcher {
                override fun evaluateJs(script: String) {
                    val reqId = Regex("""exec\("([^"]+)"""").find(script)!!.groupValues[1]
                    val payload = JSONObject()
                        .put("reqId", reqId)
                        .put("stdout", "")
                        .put("stderr", "sh: notfound: command not found\n")
                        .put("exitCode", 127)
                        .put("error", JSONObject.NULL)
                        .toString()
                    bridge.onExecResult(payload)
                }
            },
            callbackEmitter = { _, _ -> }
        )

        val result = bridge.exec("notfound", timeoutMs = 5_000L)
        assertFalse(result.isSuccess)
        assertEquals(127, result.exitCode)
        assertTrue(result.stderr.contains("command not found"))
    }

    @Test
    fun extraKeysEncodeControlAndArrows() {
        assertEquals("\u0003", ExtraKeysEncoder.encodeModifiedChar('c', ctrl = true, alt = false))
        assertEquals("\u001B[A", ExtraKeysEncoder.encodeKey(ExtraKey.UP))
        assertEquals("\t", ExtraKeysEncoder.encodeKey(ExtraKey.TAB))
    }

    @Test
    fun syncDiskDispatchesWindowSyncJs() {
        val dispatched = mutableListOf<String>()
        val bridge = LinuxKernelBridgeCore(
            dispatcher = object : JsDispatcher {
                override fun evaluateJs(script: String) {
                    dispatched.add(script)
                }
            },
            callbackEmitter = { _, _ -> }
        )
        bridge.syncDisk()
        assertEquals(1, dispatched.size)
        assertTrue(dispatched[0].contains("window.ultimatoolLinux.sync()"))
    }
}
