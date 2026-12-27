package dev.ultimatool.android.daemon

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class DaemonQrParserTest {
    @Test
    fun parsesUltimatoolPairUriWithNgrokDomainAndEncodedFields() {
        val uri = "ultimatool://pair?name=Home%20Linux%20PC&url=https%3A%2F%2Fabc123.ngrok-free.app&token=sec%2Bret%2F1"
        val parsed = DaemonQrParser.parse(uri)
        assertNotNull(parsed)
        assertEquals("Home Linux PC", parsed!!.name)
        assertEquals("https://abc123.ngrok-free.app", parsed.baseUrl)
        assertEquals("sec+ret/1", parsed.bearerToken)
    }

    @Test
    fun parsesJsonFallbackAndRejectsGarbage() {
        val parsed = DaemonQrParser.parse("""{"name":"Win PC","url":"http://192.168.0.106:40725","token":"tok"}""")
        assertNotNull(parsed)
        assertEquals("Win PC", parsed!!.name)
        assertEquals("http://192.168.0.106:40725", parsed.baseUrl)
        assertEquals("tok", parsed.bearerToken)

        assertNull(DaemonQrParser.parse("https://example.com"))
        assertNull(DaemonQrParser.parse(""))
    }
}
