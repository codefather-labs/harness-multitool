package dev.ultimatool.android.ui

import androidx.compose.ui.graphics.Color
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class MarkdownParserTest {
    @Test
    fun parsesHeadingsListsQuotesTablesCodeAndMermaidBlocks() {
        val md = """
            ### Что сделано очень сильно

            Если смотреть на **Harness Multitool** с `journal_add` и [доками](https://ultimatool.dev):

            1. **Граф памяти**
            - Узлы и связи
              - Вложенный пункт

            > Инженерно зрелый харнес

            | Компонент | Статус |
            | --- | --- |
            | Markdown | Ready |
            | Graphs | Ready |

            ```kotlin
            val ok = true
            ```

            ```mermaid
            flowchart LR
              A[Start] --> B[Done]
            ```

            ---
        """.trimIndent()

        val blocks = parseMarkdownBlocks(md)
        assertTrue(blocks[0] is MarkdownBlock.Heading)
        assertEquals(3, (blocks[0] as MarkdownBlock.Heading).level)
        assertEquals("Что сделано очень сильно", (blocks[0] as MarkdownBlock.Heading).text)

        assertTrue(blocks[1] is MarkdownBlock.Paragraph)
        val inline = buildInlineMarkdownAnnotatedString(
            (blocks[1] as MarkdownBlock.Paragraph).text,
            Color.DarkGray,
            Color.Cyan,
            Color.Blue
        )
        assertTrue(inline.text.contains("Harness Multitool"))
        assertTrue(inline.text.contains("journal_add"))
        assertTrue(inline.text.contains("доками"))
        assertTrue(!inline.text.contains("**"))

        assertTrue(blocks.any { it is MarkdownBlock.OrderedItem && it.number == "1." })
        assertTrue(blocks.any { it is MarkdownBlock.BulletItem && it.indent == 0 })
        assertTrue(blocks.any { it is MarkdownBlock.BulletItem && it.indent == 1 })
        assertTrue(blocks.any { it is MarkdownBlock.BlockQuote && it.text.contains("Инженерно зрелый") })

        val table = blocks.filterIsInstance<MarkdownBlock.Table>().first()
        assertEquals(listOf("Компонент", "Статус"), table.headers)
        assertEquals(2, table.rows.size)
        assertEquals("Ready", table.rows[0][1])

        val code = blocks.filterIsInstance<MarkdownBlock.CodeBlock>().first()
        assertEquals("kotlin", code.language)
        assertEquals("val ok = true", code.code)

        val mermaid = blocks.filterIsInstance<MarkdownBlock.MermaidBlock>().first()
        assertTrue(mermaid.source.contains("A[Start] --> B[Done]"))

        assertTrue(blocks.last() is MarkdownBlock.HorizontalRule)
    }

    @Test
    fun parsesMermaidFlowchartNodesAndEdgeLabels() {
        val src = """
            flowchart LR
              A[Start] --> B[Build APK]
              B -->|ok| C[Deploy]
        """.trimIndent()
        val parsed = parseMermaidGraph(src)
        assertEquals(3, parsed.nodes.size)
        assertEquals("Start", parsed.nodes[0].text)
        assertEquals("Build APK", parsed.nodes[1].text)
        assertEquals("Deploy", parsed.nodes[2].text)
        assertEquals(2, parsed.edges.size)
        assertEquals("ok", parsed.edges[1].label)
    }
}
