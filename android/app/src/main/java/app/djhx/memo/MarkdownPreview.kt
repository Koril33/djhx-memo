package app.djhx.memo

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Checkbox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LocalMinimumInteractiveComponentSize
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import org.commonmark.ext.gfm.strikethrough.Strikethrough
import org.commonmark.node.BlockQuote
import org.commonmark.node.BulletList
import org.commonmark.node.Code
import org.commonmark.node.Emphasis
import org.commonmark.node.FencedCodeBlock
import org.commonmark.node.HardLineBreak
import org.commonmark.node.Heading
import org.commonmark.node.HtmlBlock
import org.commonmark.node.HtmlInline
import org.commonmark.node.Image
import org.commonmark.node.IndentedCodeBlock
import org.commonmark.node.Link
import org.commonmark.node.ListBlock
import org.commonmark.node.ListItem
import org.commonmark.node.Node
import org.commonmark.node.OrderedList
import org.commonmark.node.Paragraph
import org.commonmark.node.SoftLineBreak
import org.commonmark.node.StrongEmphasis
import org.commonmark.node.ThematicBreak
import org.commonmark.node.Text as TextNode

@Composable
internal fun MarkdownPreview(
    source: String,
    editable: Boolean,
    codeHighlights: CodeHighlights? = null,
    modifier: Modifier = Modifier,
    images: PreviewPages? = null,
    imageGateway: CoreGateway? = null,
    outline: PreviewOutline? = null,
    onTask: (Int) -> Unit,
    onLink: (String) -> Unit
) {
    val withPositions = !images?.nodes.isNullOrEmpty()
    val placeholders = remember(images) { images ?: PreviewPages(emptyList(), null) }
    val tree = remember(source, withPositions) { MarkdownSafety.parse(source, withPositions) }
    val lines = remember(source) { source.lines() }
    val style = rememberMarkdownStyle(isLargeNote(source))
    val scroll = rememberScrollState()
    val viewport = remember(scroll) { AttachmentViewport(scroll) }
    val attachments = remember(source, images, viewport, imageGateway) {
        if (!withPositions || imageGateway == null) return@remember null
        AttachmentRendering(source, images, viewport, imageGateway::decodeImage)
    }
    val opened = images?.opened
    if (imageGateway != null && images != null && opened != null) {
        opened.`object`?.let { grant ->
            key(grant) {
                // Every occurrence, including offscreen and repeated references, already
                // has a source-ordered core node. Never infer authority from the UI tree.
                ImageViewer(images.nodes, images.nodes.indexOf(opened), imageGateway, images.showActions) {
                    images.opened = null
                }
            }
        }
    }
    CompositionLocalProvider(
        LocalMarkdownStyle provides style,
        LocalPreviewOutline provides outline,
        LocalAttachmentRendering provides attachments,
        LocalImageStatus provides placeholders
    ) {
        Box(
            modifier.attachmentViewport(viewport).onGloballyPositioned { outline?.pane = it }.verticalScroll(scroll),
            contentAlignment = Alignment.TopCenter
        ) {
            Column(
                Modifier.widthIn(max = 640.dp).fillMaxWidth().padding(horizontal = 20.dp, vertical = 24.dp)
            ) {
                MarkdownChildren(tree, lines, editable, onTask, onLink, codeHighlights, MarkdownContext())
            }
        }
    }
}

private fun Node.children(): List<Node> = buildList {
    var node = firstChild
    while (node != null) {
        add(node)
        node = node.next
    }
}

internal fun standaloneImage(paragraph: Paragraph): Image? = paragraph.children()
    .filterNot { it is TextNode && it.literal.isBlank() || it is org.commonmark.node.SoftLineBreak }
    .singleOrNull() as? Image

private fun blockKind(node: Node): BlockKind = when (node) {
    is Heading -> when (node.level) {
        1 -> BlockKind.H1
        2 -> BlockKind.H2
        3 -> BlockKind.H3
        else -> BlockKind.H4_6
    }
    is BulletList, is OrderedList -> BlockKind.LIST
    is BlockQuote -> BlockKind.QUOTE
    is FencedCodeBlock, is IndentedCodeBlock -> BlockKind.CODE
    is ThematicBreak -> BlockKind.RULE
    else -> BlockKind.PARAGRAPH
}

@Composable
private fun MarkdownChildren(
    node: Node,
    lines: List<String>,
    editable: Boolean,
    onTask: (Int) -> Unit,
    onLink: (String) -> Unit,
    codeHighlights: CodeHighlights?,
    context: MarkdownContext
) {
    val children = node.children()
    children.forEachIndexed { index, block ->
        val previous = if (index == 0) null else blockKind(children[index - 1])
        MarkdownBlock(block, lines, editable, onTask, onLink, codeHighlights, context.copy(previous = previous))
    }
}

@Composable
private fun MarkdownBlock(
    block: Node,
    lines: List<String>,
    editable: Boolean,
    onTask: (Int) -> Unit,
    onLink: (String) -> Unit,
    codeHighlights: CodeHighlights?,
    context: MarkdownContext,
    dropTask: Boolean = false,
    completed: Boolean = false
) {
    val kind = blockKind(block)
    val spaceBefore = if (context.previous == null) 0.dp else gapBetween(context.previous!!, kind)
    val outline = LocalPreviewOutline.current
    val line = if (block is Heading && block.parent is org.commonmark.node.Document) {
        block.sourceSpans.firstOrNull()?.lineIndex
    } else {
        null
    }
    val anchor = if (outline != null && line != null) {
        Modifier.onGloballyPositioned { outline.headings[line] = it }
    } else {
        Modifier
    }
    Column(Modifier.fillMaxWidth().padding(top = spaceBefore).then(anchor)) {
        when (block) {
            is Heading -> MarkdownText(block, onLink, heading = block.level)
            is Paragraph -> {
                val renderer = LocalAttachmentRendering.current
                val resource = standaloneImage(block)
                val image = resource?.let { renderer?.node(it) }
                val table = remember(block) { tableRows(block, lines) }
                if (table != null) {
                    SimpleTable(table)
                } else if (image != null && renderer != null && !dropTask) {
                    renderer.Standalone(image)
                } else if (resource != null && !dropTask) {
                    MissingImage(resource, LocalImageStatus.current)
                } else {
                    MarkdownText(block, onLink, dropTask = dropTask, completed = completed)
                }
            }
            is FencedCodeBlock -> {
                val code = block.literal.removeSuffix("\n")
                CodeBlock(
                    code,
                    codeHighlights?.previewSpans(block.info.orEmpty(), code).orEmpty(),
                    block.sourceSpans.firstOrNull()?.lineIndex
                )
            }
            is IndentedCodeBlock -> CodeBlock(
                block.literal.removeSuffix("\n"),
                key = block.sourceSpans.firstOrNull()?.lineIndex
            )
            is HtmlBlock -> MarkdownText(block, onLink)
            is ThematicBreak -> HorizontalDivider(color = LocalMarkdownStyle.current.ruleColor)
            is BlockQuote -> Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min)) {
                Box(Modifier.width(3.dp).fillMaxHeight().background(LocalMarkdownStyle.current.quoteBar))
                Column(Modifier.weight(1f).padding(start = 12.dp)) {
                    MarkdownChildren(
                        block,
                        lines,
                        editable,
                        onTask,
                        onLink,
                        codeHighlights,
                        context
                    )
                }
            }
            is BulletList, is OrderedList -> ListBlock(
                block,
                lines,
                editable,
                onTask,
                onLink,
                codeHighlights,
                context
            )
            else -> MarkdownChildren(
                block,
                lines,
                editable,
                onTask,
                onLink,
                codeHighlights,
                context
            )
        }
    }
}

@Composable
private fun ListBlock(
    block: Node,
    lines: List<String>,
    editable: Boolean,
    onTask: (Int) -> Unit,
    onLink: (String) -> Unit,
    codeHighlights: CodeHighlights?,
    context: MarkdownContext
) {
    val ordered = block is OrderedList
    val tight = (block as? ListBlock)?.isTight ?: false
    val items = block.children().filterIsInstance<ListItem>()
    val start = if (ordered) (block as OrderedList).markerStartNumber ?: 1 else 1
    val delimiter = if (ordered && (block as OrderedList).markerDelimiter == ")") ")" else "."
    val style = LocalMarkdownStyle.current
    val density = LocalDensity.current
    val textMeasurer = rememberTextMeasurer()
    val markerStyle = style.body.copy(fontFeatureSettings = "tnum")
    // Measure the widest marker so the content column starts after the longest
    // number and the gutter gap is explicit, independent of the column width.
    val widestMarker = if (ordered) "${start + items.size - 1}$delimiter" else "•"
    val markerWidth = with(density) {
        maxOf(textMeasurer.measure(AnnotatedString(widestMarker), markerStyle).size.width.toDp(), 12.dp)
    }
    // Loose lists follow the paragraph leading; tight lists stay minimal.
    val itemGap = if (tight) 4.dp else BlockKind.PARAGRAPH.spacing.top
    // Center the 20dp checkbox on the first line's glyph (body line box centers it).
    val checkboxTopPadding = with(density) { ((style.body.lineHeight?.toDp() ?: 27.dp) - 20.dp) / 2 }
    Column {
        items.forEachIndexed { index, item ->
            if (index > 0) Box(Modifier.height(itemGap))
            val task = MarkdownSafety.taskLine(item, lines)
            Row(Modifier.fillMaxWidth()) {
                if (task != null) {
                    val taskLabel = stringResource(R.string.task_accessibility, task.first + 1)
                    CompositionLocalProvider(LocalMinimumInteractiveComponentSize provides Dp.Unspecified) {
                        Checkbox(
                            modifier = Modifier.padding(top = checkboxTopPadding).size(20.dp)
                                .semantics { contentDescription = taskLabel },
                            checked = task.second,
                            enabled = editable,
                            onCheckedChange = { onTask(task.first) }
                        )
                    }
                } else {
                    Marker(
                        if (ordered) "${start + index}$delimiter" else bulletFor(context.listLevel),
                        markerWidth,
                        if (ordered) TextAlign.End else TextAlign.Start
                    )
                }
                Box(Modifier.width(style.listGutter))
                Column(Modifier.weight(1f)) {
                    val children = item.children()
                    children.forEachIndexed { childIndex, child ->
                        val previous = if (childIndex == 0) null else blockKind(children[childIndex - 1])
                        val childContext = context.copy(previous = previous, listLevel = context.listLevel + 1)
                        MarkdownBlock(
                            child,
                            lines,
                            editable,
                            onTask,
                            onLink,
                            codeHighlights,
                            childContext,
                            dropTask = task != null && childIndex == 0,
                            completed = task?.second == true
                        )
                    }
                }
            }
        }
    }
}

private fun bulletFor(level: Int): String = when (level % 3) {
    0 -> "•"
    1 -> "◦"
    else -> "▪"
}

@Composable
private fun Marker(label: String, markerWidth: Dp, textAlign: TextAlign) {
    Text(
        label,
        Modifier.width(markerWidth),
        textAlign = textAlign,
        style = LocalMarkdownStyle.current.body.copy(fontFeatureSettings = "tnum"),
        maxLines = 1,
        softWrap = false,
    )
}

@Composable
private fun CodeBlock(code: String, spans: List<CodeSpan> = emptyList(), key: Int? = null) {
    val dark = LocalDarkAppearance.current
    val style = LocalMarkdownStyle.current
    val highlighted = remember(code, spans, dark) {
        buildAnnotatedString {
            append(code)
            spans.forEach { span -> addStyle(SpanStyle(color = span.kind.color(dark)), span.start, span.end) }
        }
    }
    androidx.compose.runtime.key(key) {
        Text(
            highlighted,
            Modifier.fillMaxWidth().background(style.codeBackground, RoundedCornerShape(8.dp))
                .horizontalScroll(rememberScrollState()).padding(12.dp),
            style = style.code,
            fontFamily = FontFamily.Monospace,
            softWrap = false
        )
    }
}

@Composable
private fun MarkdownText(
    node: Node,
    onLink: (String) -> Unit,
    heading: Int? = null,
    dropTask: Boolean = false,
    completed: Boolean = false
) {
    val style = LocalMarkdownStyle.current
    val imageTemplate = imageLabels(LocalImageStatus.current)
    val attachments = LocalAttachmentRendering.current
    val (initial, inline) = remember(node, style, onLink, imageTemplate, attachments) {
        val images = mutableMapOf<String, InlineTextContent>()
        val annotated = buildAnnotatedString {
            appendInline(node, style, onLink, imageTemplate, attachments, images)
        }
        annotated to images.toMap()
    }
    var annotated = initial
    if (dropTask && Regex("^\\[[ xX]\\]\\s*").containsMatchIn(annotated.text)) {
        val length = Regex("^\\[[ xX]\\]\\s*").find(annotated.text)!!.value.length
        annotated = annotated.subSequence(length, annotated.length)
    }
    if (completed) {
        annotated = buildAnnotatedString {
            pushStyle(SpanStyle(color = style.completed, textDecoration = TextDecoration.LineThrough))
            append(annotated)
            pop()
        }
    }
    val textStyle = when (heading) {
        1 -> style.h1
        2 -> style.h2
        3 -> style.h3
        4 -> style.h4
        5 -> style.h5
        6 -> style.h6
        else -> style.body
    }
    Text(annotated, style = textStyle, inlineContent = inline)
}

private fun AnnotatedString.Builder.appendInline(
    node: Node,
    style: MarkdownStyle,
    onLink: (String) -> Unit,
    imageTemplate: ImageLabels,
    attachments: AttachmentRendering?,
    images: MutableMap<String, InlineTextContent>
) {
    fun AnnotatedString.Builder.appendChildren(child: Node) = appendInline(
        child,
        style,
        onLink,
        imageTemplate,
        attachments,
        images
    )
    node.children().forEach { child ->
        when (child) {
            is TextNode -> append(child.literal)
            is SoftLineBreak -> append("\n")
            is HardLineBreak -> append("\n")
            is Code -> {
                pushStyle(SpanStyle(fontFamily = FontFamily.Monospace, background = style.inlineCodeBackground))
                append(child.literal)
                pop()
            }
            is Emphasis -> {
                pushStyle(style.emphasis.toSpanStyle())
                appendChildren(child)
                pop()
            }
            is StrongEmphasis -> {
                pushStyle(style.strong.toSpanStyle())
                appendChildren(child)
                pop()
            }
            is Strikethrough -> {
                pushStyle(style.strikethrough.toSpanStyle())
                appendChildren(child)
                pop()
            }
            is Link -> {
                val allowed = MarkdownSafety.safeLink(child.destination)
                if (allowed) {
                    pushLink(
                        LinkAnnotation.Url(
                            child.destination,
                            TextLinkStyles(style.link.toSpanStyle())
                        ) {
                            if (MarkdownSafety.safeLink(child.destination)) onLink(child.destination)
                        }
                    )
                }
                appendChildren(child)
                if (allowed) {
                    pop()
                }
            }
            is Image -> {
                val authorized = attachments?.node(child)
                if (authorized != null) {
                    val key = "attachment-${authorized.start}"
                    images[key] = attachments.inline(authorized)
                    appendInlineContent(key, authorized.alt.ifBlank { "\uFFFC" })
                } else {
                    val alt = buildAnnotatedString { appendInline(child, style, onLink, imageTemplate, null, images) }
                    append("[")
                    append(alt.text.takeIf(String::isNotBlank)?.plus(" · ").orEmpty())
                    append(imageTemplate.label(child.destination))
                    append("]")
                }
            }
            is HtmlInline -> append(child.literal)
            else -> appendChildren(child)
        }
    }
}

private fun TextStyle.toSpanStyle(): SpanStyle = SpanStyle(
    color = color,
    fontSize = fontSize,
    fontWeight = fontWeight,
    fontStyle = fontStyle,
    fontFamily = fontFamily,
    textDecoration = textDecoration,
    background = background,
    letterSpacing = letterSpacing
)
