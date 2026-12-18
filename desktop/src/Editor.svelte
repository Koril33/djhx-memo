<script lang="ts">
  import Icon from './Icon.svelte';
  import { bindImageDropHint, MAX_IMAGE_BATCH, type ImageDropHint } from './lib/image-drop';
  import { createTranslator, type Language } from './lib/i18n';
  import type { CodeHighlights } from './lib/code-highlights';
  import { onMount } from 'svelte';
  import { DocumentStates } from './lib/document-states';
  import { claimSourceScroll } from './lib/split-scroll';
  import { drawnSelection } from './lib/drawn-selection';
  import { generatedImageBlob, readClipboardBlob } from './lib/webkitPaste';
  import { LintController, type LintState } from './lib/lint-controller';
  import { ruleDescriptions } from './lib/markdown-lint';
  import {
    EditorState,
    Transaction,
    Compartment,
    StateEffect,
    StateField,
  } from '@codemirror/state';
  import {
    Decoration,
    EditorView,
    keymap,
    highlightActiveLine,
    lineNumbers,
    placeholder,
    type DecorationSet,
  } from '@codemirror/view';
  import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands';
  import { markdown } from '@codemirror/lang-markdown';
  import { defaultHighlightStyle, syntaxHighlighting, HighlightStyle } from '@codemirror/language';
  import {
    findNext,
    highlightSelectionMatches,
    search,
    searchKeymap,
    setSearchQuery,
    SearchQuery,
  } from '@codemirror/search';
  import { createFindPanel, openFind } from './lib/find-panel';
  import type { EditorFindApi } from './lib/types';

  export let language: Language = 'en';
  export let value = '';
  export let documentId = '';
  export let createdFromDraft: string | undefined = undefined;
  export let documentGeneration = '';
  export let cacheable = true;
  export let initialPosition:
    | {
        top: number;
        selection: EditorState['selection'];
        scroll?: ReturnType<EditorView['scrollSnapshot']>;
      }
    | undefined = undefined;
  export let drawEditorSelection = false;
  export let taskBefore: string | undefined = undefined;
  const documentStates = new DocumentStates();
  export let highlights: CodeHighlights | undefined = undefined;
  export let composing = false;
  export let readonly = false;
  export let onPasteImage: ((file: File | (() => Promise<File>) | null) => void) | undefined =
    undefined;
  export let onEdit: (content: string) => void;
  export let onBlur: () => void;
  export let onComposition: (active: boolean) => void;
  export let onFocus: (() => void) | undefined = undefined;
  export let onFindApi: ((api: EditorFindApi) => void) | undefined = undefined;
  export let onOutlineApi:
    ((api: { jump: (line: number) => void } | undefined) => void) | undefined = undefined;
  let host: HTMLDivElement;
  let view: EditorView | undefined;
  let compositionEnd: ReturnType<typeof setTimeout> | undefined;
  export let lintEnabled = false;
  export let onView: ((view: EditorView | undefined) => void) | undefined = undefined;
  export let onLintApi: ((open: (() => void) | undefined) => void) | undefined = undefined;
  let lintState: LintState = { phase: 'off', issues: [], truncated: false };
  let lintPanel = false;
  let lintModule: typeof import('@codemirror/lint') | undefined;
  let lintLoader: Promise<void> | undefined;
  const lintConfig = new Compartment();
  const lintController = new LintController((next) => {
    lintState = next;
  });
  async function configureLint(enabled: boolean) {
    if (!enabled) {
      view?.dispatch({ effects: lintConfig.reconfigure([]) });
      lintPanel = false;
      return;
    }
    lintLoader ??= import('@codemirror/lint').then((module) => {
      lintModule = module;
    });
    try {
      await lintLoader;
      if (view && lintEnabled && lintModule)
        view.dispatch({ effects: lintConfig.reconfigure(lintModule.linter(null)) });
    } catch {
      lintState = { phase: 'failed', issues: [], truncated: false };
    }
  }
  let dropHint: ImageDropHint | null = null;
  $: t = createTranslator(language);
  $: if (view) void configureLint(lintEnabled);
  $: lintController.update(value, lintEnabled, composing);
  // compositionStarted also covers the interval before the first IME candidate.
  // A paused or pending check should not dispatch an empty transaction per key.
  $: if (
    view &&
    lintEnabled &&
    lintModule &&
    language &&
    !composing &&
    !view.compositionStarted &&
    (lintState.issues.length || lintModule.diagnosticCount(view.state))
  ) {
    view.dispatch({
      effects: lintModule.setDiagnosticsEffect.of(
        lintState.issues.map((issue) => ({
          from: issue.from,
          to: issue.to,
          severity: 'warning' as const,
          message: `${issue.rule} · ${ruleDescriptions[issue.rule]?.[language === 'zh-CN' ? 0 : 1] ?? issue.rule}`,
        })),
      ),
    });
  }
  const writable = new Compartment();
  const localized = new Compartment();
  const setCodeColors = StateEffect.define<DecorationSet>();
  const codeColors = StateField.define<DecorationSet>({
    create: () => Decoration.none,
    update(current, transaction) {
      return (
        transaction.effects.find((effect) => effect.is(setCodeColors))?.value ??
        (transaction.docChanged ? Decoration.none : current)
      );
    },
    provide: (field) => EditorView.decorations.from(field),
  });
  function languageExtensions(locale: Language) {
    const t = createTranslator(locale);
    return [
      placeholder(t('editorPlaceholder')),
      EditorView.contentAttributes.of({ 'aria-label': t('noteEditor') }),
    ];
  }

  const theme = EditorView.theme({
    '&': { height: '100%', fontSize: '15px', backgroundColor: 'transparent' },
    '.cm-scroller': {
      fontFamily: 'inherit',
      lineHeight: '1.70',
    },
    '.cm-content': { padding: '32px 24px 96px', caretColor: 'var(--green)' },
    '.cm-cursor': { borderLeftColor: 'var(--green)' },
    '.cm-line': { padding: '0 6px' },
    '.cm-activeLine': { backgroundColor: 'var(--editor-active)' },
    '.cm-selectionBackground': { backgroundColor: 'var(--editor-selection) !important' },
    '&.cm-focused': { outline: 'none' },
    '.cm-placeholder': { color: 'var(--muted)' },
    '.cm-gutters': {
      backgroundColor: 'transparent',
      color: 'var(--muted)',
      borderRight: 'none',
    },
    '.cm-lineNumbers .cm-gutterElement': {
      boxSizing: 'border-box',
      minWidth: '48px',
      padding: '0 12px 0 8px',
      textAlign: 'right',
      fontVariantNumeric: 'tabular-nums',
    },
  });

  function createDocument(text: string, selection?: EditorState['selection']) {
    return EditorState.create({
      doc: text,
      selection,
      extensions: [
        history(),
        // WebKitGTK can leave a native caret rectangle after a note changes
        // while the editor is blurred. Keep the real selection for input.
        drawEditorSelection ? drawnSelection : [],
        highlightActiveLine(),
        lineNumbers(),
        markdown(),
        codeColors,
        syntaxHighlighting(
          HighlightStyle.define(
            defaultHighlightStyle.specs.map((spec) =>
              typeof spec.color === 'string'
                ? { ...spec, color: `var(--syntax-${spec.color.replace('#', '')})` }
                : spec,
            ),
          ),
        ),
        // Q2 (0.2.0): CodeMirror's search match highlighter iterates only
        // `view.visibleRanges`, so large notes already decorate just the
        // visible/current hits. `countMatches`/`findNext`/`findPrevious` below
        // stay full-document, keeping the complete count and navigation accurate.
        search({
          top: true,
          literal: true,
          caseSensitive: false,
          createPanel: (editorView) => createFindPanel(editorView, createTranslator(language)),
        }),
        highlightSelectionMatches(),
        keymap.of([
          {
            key: 'Ctrl-h',
            run(view) {
              if (view.composing) return false;
              openFind(view, true);
              return true;
            },
          },
          ...searchKeymap,
          ...defaultKeymap,
          ...historyKeymap,
          indentWithTab,
        ]),
        EditorView.lineWrapping,
        theme,
        localized.of(languageExtensions(language)),
        writable.of(EditorState.readOnly.of(readonly)),
        lintConfig.of([]),
        EditorView.updateListener.of((update) => {
          if (
            update.docChanged &&
            !update.transactions.every((t) => t.annotation(Transaction.remote))
          ) {
            onEdit(documentStates.read(update.state.doc));
          }
        }),
        EditorView.domEventHandlers({
          paste(event) {
            const clip = event.clipboardData;
            if (
              !event.isTrusted ||
              readonly ||
              !onPasteImage ||
              !clip ||
              clip.getData('text/plain')
            )
              return false;
            const files = Array.from(clip.files);
            if (!files.some((file) => file.type.startsWith('image/'))) return false;
            event.preventDefault();
            onPasteImage(files.length === 1 ? files[0] : null);
            return true;
          },
          blur: () => {
            onBlur();
          },
          focus: () => {
            onFocus?.();
          },
          compositionstart: () => {
            // The prior IME commit may still be awaiting the browser's final
            // input event. Its deferred callback cannot end this composition.
            clearTimeout(compositionEnd);
            onComposition(true);
          },
          compositionend: () => {
            clearTimeout(compositionEnd);
            compositionEnd = setTimeout(() => onComposition(false), 0);
          },
        }),
      ],
    });
  }

  onMount(() => {
    const editor = new EditorView({
      parent: host,
      state: createDocument(value, initialPosition?.selection),
      scrollTo: initialPosition?.scroll,
    });
    const unbindDrop = bindImageDropHint(editor, (hint) => (dropHint = hint));
    // Seed the scroller before the first layout. CodeMirror then refines its
    // estimated line heights using the saved document anchor.
    const initialScroll = initialPosition?.scroll;
    const initialState = editor.state;
    let restoreFrame = 0;
    const restoreListeners = new AbortController();
    const restoreAnchor = () => {
      cancelAnimationFrame(restoreFrame);
      restoreFrame = requestAnimationFrame(() => {
        if (
          initialScroll &&
          editor.state.doc === initialState.doc &&
          editor.state.selection.eq(initialState.selection)
        )
          editor.dispatch({ effects: initialScroll });
      });
    };
    if (initialScroll && initialPosition) {
      editor.scrollDOM.scrollTop = initialPosition.top;
      restoreAnchor();
      // WebKit can scroll the contenteditable to the top on its first keyboard
      // focus. Preserve the restored viewport until the user navigates it.
      const options = { signal: restoreListeners.signal, once: true };
      editor.contentDOM.addEventListener('focus', restoreAnchor, options);
      for (const type of ['wheel', 'pointerdown', 'touchstart'])
        editor.scrollDOM.addEventListener(
          type,
          () => {
            restoreListeners.abort();
            cancelAnimationFrame(restoreFrame);
          },
          { ...options, passive: true },
        );
    }
    // Some WebKitGTK versions expose a blank paste followed by insertFromPaste.
    // Allow exactly that event pair in the same task, before CodeMirror's empty-paste fallback.
    let emptyPaste = false;
    const restorePasteStyle = () => {
      emptyPaste = false;
      editor.contentDOM.style.removeProperty('-webkit-user-modify');
    };
    const blank = (e: ClipboardEvent) => {
      if (
        /Linux/.test(navigator.userAgent) &&
        e.isTrusted &&
        !readonly &&
        !editor.composing &&
        onPasteImage &&
        editor.hasFocus &&
        e.clipboardData?.types.length === 0
      ) {
        emptyPaste = true;
        // CodeMirror's plaintext-only CSS strips WebKit's native bitmap marker before beforeinput.
        // This temporary override never authorizes insertion of HTML into the document.
        editor.contentDOM.style.setProperty('-webkit-user-modify', 'read-write');
        setTimeout(restorePasteStyle, 0);
        e.stopImmediatePropagation();
      }
    };
    const before = (e: InputEvent) => {
      if (!emptyPaste || !e.isTrusted || e.inputType !== 'insertFromPaste') return;
      restorePasteStyle();
      e.preventDefault();
      e.stopImmediatePropagation();
      const d = e.dataTransfer;
      if (!d || !editor.hasFocus || readonly || editor.composing) return;
      const plain = d.getData('text/plain');
      if (plain) {
        editor.dispatch({ ...editor.state.replaceSelection(plain), userEvent: 'input.paste' });
        return;
      }
      const url = generatedImageBlob(
        d.getData('text/html'),
        `${location.protocol}//${location.host}`,
      );
      if (url && editor.hasFocus && !readonly && onPasteImage)
        onPasteImage(() => readClipboardBlob(url));
    };
    editor.contentDOM.addEventListener('paste', blank, true);
    editor.contentDOM.addEventListener('beforeinput', before, true);
    view = editor;
    onView?.(editor);
    onLintApi?.(() => {
      lintPanel = true;
    });
    onFindApi?.({
      open: (replace) => openFind(editor, replace),
      run: (query) => {
        editor.dispatch({
          effects: setSearchQuery.of(
            new SearchQuery({ search: query, literal: true, caseSensitive: false }),
          ),
        });
        claimSourceScroll(editor);
        findNext(editor);
        editor.focus();
      },
      focus: () => editor.focus(),
    });
    onOutlineApi?.({
      jump(line) {
        if (
          !view ||
          composing ||
          view.compositionStarted ||
          !Number.isSafeInteger(line) ||
          line < 0 ||
          line >= view.state.doc.lines ||
          documentStates.read(view.state.doc) !== normalizedValue
        )
          return;
        const pos = view.state.doc.line(line + 1).from;
        claimSourceScroll(view, pos);
        view.dispatch({ effects: EditorView.scrollIntoView(pos, { y: 'center' }) });
        view.focus();
      },
    });
    return () => {
      clearTimeout(compositionEnd);
      restoreListeners.abort();
      cancelAnimationFrame(restoreFrame);
      lintController.cancel();
      onView?.(undefined);
      onLintApi?.(undefined);
      onOutlineApi?.(undefined);
      editor.contentDOM.removeEventListener('paste', blank, true);
      editor.contentDOM.removeEventListener('beforeinput', before, true);
      unbindDrop();
      editor.destroy();
    };
  });

  $: normalizedValue = value.replace(/\r\n?/g, '\n');
  $: if (view && !composing && !view.compositionStarted) {
    const saved = documentStates.activateView(
      documentId,
      documentGeneration,
      normalizedValue,
      cacheable,
      view,
      createdFromDraft,
    );
    if (saved !== undefined && !view.compositionStarted) {
      const installed = saved?.state ?? createDocument(normalizedValue);
      view.setState(installed);
      // Pixel offsets drift while CodeMirror measures virtualized lines. Its snapshot
      // anchors restoration to a document position and survives height estimation.
      view.dispatch({
        effects:
          saved?.scroll ??
          EditorView.scrollIntoView(0, {
            y: 'start',
            x: 'start',
            yMargin: 0,
            xMargin: 0,
          }),
      });
      view = view;
    }
  }
  $: if (view && !composing && !view.compositionStarted) {
    // CodeMirror owns composition. A state/event refresh must not interrupt the IME.
    const current = documentStates.read(view.state.doc);
    if (current !== normalizedValue) {
      let from = 0;
      let to = current.length;
      let end = normalizedValue.length;
      // A confirmed task write has one changed ASCII marker. Apply only that
      // replacement so the active document's cursor and viewport stay put.
      if (taskBefore?.replace(/\r\n?/g, '\n') === current && current.length === end) {
        while (from < end && current[from] === normalizedValue[from]) from++;
        while (to > from && current[to - 1] === normalizedValue[to - 1]) to--;
        end = to;
      }
      view.dispatch({
        changes: { from, to, insert: normalizedValue.slice(from, end) },
        annotations: Transaction.remote.of(true),
      });
    }
  }
  $: if (
    view &&
    !composing &&
    !view.compositionStarted &&
    documentStates.read(view.state.doc) === normalizedValue
  ) {
    // A document change already clears this field. Most plain and long notes
    // never need a second transaction to clear the same empty decorations.
    if (highlights?.source_spans.length || view.state.field(codeColors).size) {
      const marks = highlights?.source_spans.map(({ start, end, kind }) =>
        Decoration.mark({ class: `code-token-${kind}` }).range(start, end),
      );
      view.dispatch({
        effects: setCodeColors.of(marks?.length ? Decoration.set(marks) : Decoration.none),
      });
    }
  }
  $: if (view) view.dispatch({ effects: writable.reconfigure(EditorState.readOnly.of(readonly)) });
  // Reconfigure this compartment; the document, selection, undo history and IME view stay alive.
  $: if (view) view.dispatch({ effects: localized.reconfigure(languageExtensions(language)) });
</script>

<div class="editor-source-content">
  {#if lintEnabled}<div class="lint-status" aria-live="polite">
      <button
        type="button"
        class="text-button"
        aria-expanded={lintPanel}
        on:click={() => {
          lintPanel = !lintPanel;
        }}
      >
        {t('lintProblems')} · {lintState.phase === 'ready'
          ? `${lintState.issues.length}${lintState.truncated ? '+' : ''}`
          : t(
              lintState.phase === 'paused'
                ? 'lintPaused'
                : lintState.phase === 'failed'
                  ? 'lintFailed'
                  : lintState.phase === 'checking'
                    ? 'lintChecking'
                    : 'lintPending',
            )}
      </button>
      {#if lintState.phase === 'paused' || lintState.phase === 'failed'}<button
          type="button"
          class="text-button"
          on:click={() => lintController.update(value, lintEnabled, composing, true)}
          >{t('lintCheck')}</button
        >{/if}
    </div>{/if}
  <div class="code-editor" bind:this={host}>
    {#if dropHint}
      <div
        class="image-drop-hint"
        aria-hidden="true"
        style:left={dropHint.left + 'px'}
        style:top={dropHint.top + 'px'}
        style:width={dropHint.width + 'px'}
        style:height={dropHint.height + 'px'}
      >
        <div
          class="drop-label"
          style:align-self={dropHint.placement}
          class:compact={dropHint.height < 270 || dropHint.width < 270}
        >
          <Icon name="image" size={24} />
          <strong
            >{dropHint.count
              ? dropHint.count > MAX_IMAGE_BATCH
                ? t('imageBatchLimit')
                : t('dropImageCount', { count: dropHint.count })
              : t('dropImages')}</strong
          >
          <span>{t('dropFormats')}</span>
        </div>
      </div>
    {/if}
  </div>
  {#if lintEnabled && lintPanel}<section class="lint-panel" aria-label={t('lintProblems')}>
      <button
        type="button"
        class="text-button"
        on:click={() => {
          lintPanel = false;
          view?.focus();
        }}>{t('close')}</button
      >
      {#if lintState.phase === 'ready' && !lintState.issues.length}<p>{t('lintClear')}</p>{/if}
      {#each lintState.issues as issue (`${issue.rule}:${issue.from}:${issue.to}`)}<button
          type="button"
          class="lint-issue"
          on:click={() => {
            if (
              !view ||
              composing ||
              view.compositionStarted ||
              documentStates.read(view.state.doc) !== normalizedValue
            )
              return;
            claimSourceScroll(view);
            view.dispatch({
              selection: { anchor: issue.from, head: issue.to },
              scrollIntoView: true,
            });
            view.focus();
          }}
          >{issue.rule} · {issue.line}:{issue.column} · {ruleDescriptions[issue.rule]?.[
            language === 'zh-CN' ? 0 : 1
          ] ?? issue.rule}</button
        >{/each}
      {#if lintState.truncated}<p>{t('lintTruncated')}</p>{/if}
    </section>{/if}
</div>

<style>
  .image-drop-hint {
    position: absolute;
    z-index: 4;
    pointer-events: none;
    overflow: hidden;
    background: color-mix(in srgb, var(--accent) 9%, transparent);
    color: var(--ink);
    display: grid;
    place-items: center;
  }
  .image-drop-hint::before {
    content: '';
    position: absolute;
    inset: 8px;
    border: 1.5px dashed var(--accent);
    border-radius: 10px;
  }
  .drop-label {
    margin: 14px;
    display: grid;
    justify-items: center;
    gap: 5px;
    background: var(--surface);
    padding: 14px 22px;
    box-shadow: 0 3px 18px var(--shadow);
    border: 1px solid var(--border);
    border-radius: 12px;
    font-size: 14px;
    text-align: center;
  }
  .drop-label :global(svg) {
    color: var(--accent);
    margin-bottom: 3px;
  }
  .drop-label.compact {
    padding: 6px 10px;
    font-size: 12px;
  }
  .drop-label.compact :global(svg) {
    display: none;
  }
  .drop-label span {
    color: var(--muted);
    font-size: 12px;
  }
  .code-editor {
    position: relative;
    flex: 1;
    min-height: 0;
    overflow: hidden;
  }
  .editor-source-content {
    height: 100%;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .lint-status {
    display: flex;
    flex-wrap: wrap;
    border-bottom: 1px solid var(--border);
    padding: 4px 16px;
  }
  .lint-panel {
    max-height: 180px;
    overflow: auto;
    border-top: 1px solid var(--border);
    padding: 8px 16px;
    font-size: 13px;
  }
  .lint-issue {
    display: block;
    width: 100%;
    text-align: left;
    color: var(--ink);
    background: transparent;
    border: 0;
    padding: 5px;
    cursor: pointer;
  }
</style>
