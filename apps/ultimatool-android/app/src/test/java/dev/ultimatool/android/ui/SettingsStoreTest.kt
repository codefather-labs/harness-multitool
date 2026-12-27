package dev.ultimatool.android.ui

import dev.ultimatool.android.agent.ProviderKind
import dev.ultimatool.android.agent.ToolApprovalPolicy
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test
import java.io.File
import java.nio.file.Files

class SettingsStoreTest {
    @Test
    fun persistsAndReloadsProviderPolicySttAndTheme() {
        val dir = Files.createTempDirectory("ultimatool-settings").toFile()
        val file = File(dir, "settings.json")

        val store = SettingsStore(file)
        store.update {
            it.copy(
                providerKind = ProviderKind.ANTHROPIC,
                baseUrl = "https://api.anthropic.com",
                model = "claude-sonnet-4-5",
                apiKey = "sk-ant-test",
                approvalPolicy = ToolApprovalPolicy.ALLOW_ALL,
                sttLanguage = "ru-RU",
                darkTheme = false
            )
        }

        val reloaded = SettingsStore(file).settings.value
        assertEquals(ProviderKind.ANTHROPIC, reloaded.providerKind)
        assertEquals("claude-sonnet-4-5", reloaded.model)
        assertEquals("sk-ant-test", reloaded.apiKey)
        assertEquals(ToolApprovalPolicy.ALLOW_ALL, reloaded.approvalPolicy)
        assertEquals("ru-RU", reloaded.sttLanguage)
        assertFalse(reloaded.darkTheme)
    }
}
