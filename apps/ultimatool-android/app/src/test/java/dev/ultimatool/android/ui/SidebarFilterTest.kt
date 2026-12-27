package dev.ultimatool.android.ui

import dev.ultimatool.android.agent.LocalSessionSummary
import dev.ultimatool.android.daemon.DaemonTarget
import dev.ultimatool.android.daemon.RemoteAgentSession
import org.junit.Assert.assertEquals
import org.junit.Test

class SidebarFilterTest {
    @Test
    fun filtersLocalAndRemoteDaemonGroupsByQuery() {
        val local = listOf(
            LocalSessionSummary("s1", "Build Rust CLI in /workspace", 100L, 4),
            LocalSessionSummary("s2", "Install Python & ripgrep", 90L, 2)
        )
        val daemons = listOf(
            DaemonTarget("local", "Local Linux", "local://unkernel", "", isLocal = true),
            DaemonTarget(
                id = "r1",
                name = "Home Linux PC",
                baseUrl = "http://192.168.0.102:40725",
                bearerToken = "t1",
                connected = true,
                agents = listOf(
                    RemoteAgentSession("a1", "multitool-arch", "Arch", "agy", "gemini-4-neon", "/repo", true),
                    RemoteAgentSession("a2", "backend-zt", "ZT", "claude-code", "claude", "/repo", false)
                )
            ),
            DaemonTarget(
                id = "r2",
                name = "Windows Workstation",
                baseUrl = "http://192.168.0.106:40725",
                bearerToken = "t2",
                connected = true,
                agents = listOf(
                    RemoteAgentSession("a3", "linuxbox@windows", "LinuxBox", "agy", "gemini", "/win", false)
                )
            )
        )

        assertEquals(1, SidebarFilter.filterLocalSessions(local, "rust").size)
        assertEquals(2, SidebarFilter.filterRemoteDaemons(daemons, "").size)

        val byAgent = SidebarFilter.filterRemoteDaemons(daemons, "multitool-arch")
        assertEquals(1, byAgent.size)
        assertEquals(1, byAgent[0].agents.size)
        assertEquals("multitool-arch", byAgent[0].agents[0].nick)

        val byHost = SidebarFilter.filterRemoteDaemons(daemons, "windows")
        assertEquals(1, byHost.size)
        assertEquals("Windows Workstation", byHost[0].name)
    }
}
