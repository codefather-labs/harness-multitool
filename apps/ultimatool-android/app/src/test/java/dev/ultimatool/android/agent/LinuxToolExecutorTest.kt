package dev.ultimatool.android.agent

import dev.ultimatool.android.linux.LinuxCommandExecutor
import dev.ultimatool.android.linux.LinuxExecResult
import kotlinx.coroutines.test.runTest
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LinuxToolExecutorTest {
    @Test
    fun shellAndFileToolsInvokeEmbeddedLinuxSafely() = runTest {
        val commands = mutableListOf<String>()
        val fakeLinux = object : LinuxCommandExecutor {
            override suspend fun exec(command: String, timeoutMs: Long): LinuxExecResult {
                commands.add(command)
                return when {
                    command.contains("uname -a") -> LinuxExecResult("1", "Linux 7.3 aarch64\n", "", 0)
                    command.startsWith("cat ") -> LinuxExecResult("2", "hello world\n", "", 0)
                    else -> LinuxExecResult("3", "ok\n", "", 0)
                }
            }
        }
        val executor = LinuxToolExecutor(fakeLinux)

        val shellRes = executor.execute(ToolCallRequest("c1", "shell", JSONObject().put("command", "uname -a")))
        assertFalse(shellRes.isError)
        assertTrue(shellRes.output.contains("Linux 7.3 aarch64"))

        val writeRes = executor.execute(
            ToolCallRequest("c2", "write_file", JSONObject().put("path", "app/main.py").put("content", "print('hi')\n"))
        )
        assertFalse(writeRes.isError)
        assertTrue(commands.last().contains("base64 -d > '/workspace/app/main.py'"))

        val editRes = executor.execute(
            ToolCallRequest(
                "c3",
                "edit_file",
                JSONObject().put("path", "/workspace/note.txt").put("old_text", "world").put("new_text", "linux")
            )
        )
        assertFalse(editRes.isError)
        assertEquals("Updated /workspace/note.txt", editRes.output)
    }
}
