// A tiny, deterministic language server for the e2e tests (run with Bun).
//
// - initialize: completion (trigger "."), hover and definition; utf-16; incremental sync
// - after didOpen/didChange: one error diagnostic on every line containing BROKEN
// - completion: Println, Printf, Sprintf, Errorf
// - hover: markdown; definition: a location in internal/tree/node.go
// - FAKE_LSP_CRASH_ON_OPEN=1 exits on didOpen (to test the restart policy)

type Pos = { line: number; character: number }
type Msg = { id?: number | string; method?: string; params?: any; result?: any }

const docs = new Map<string, string>()
let rootUri = ''

function send(msg: Msg) {
  const body = JSON.stringify({ jsonrpc: '2.0', ...msg })
  process.stdout.write(`Content-Length: ${Buffer.byteLength(body, 'utf8')}\r\n\r\n${body}`)
}

/** utf-16 offset of an LSP position (JS strings are utf-16). */
function offsetAt(text: string, pos: Pos): number {
  let i = 0
  for (let line = 0; line < pos.line; line++) {
    const nl = text.indexOf('\n', i)
    if (nl < 0) return text.length
    i = nl + 1
  }
  const nl = text.indexOf('\n', i)
  const end = nl < 0 ? text.length : nl
  return Math.min(i + pos.character, end)
}

function publish(uri: string) {
  const text = docs.get(uri) ?? ''
  const diagnostics: any[] = []
  text.split('\n').forEach((l, line) => {
    const c = l.indexOf('BROKEN')
    if (c >= 0) {
      diagnostics.push({
        range: { start: { line, character: c }, end: { line, character: c + 6 } },
        severity: 1,
        source: 'fake',
        message: 'BROKEN is not allowed here',
      })
    }
  })
  send({ method: 'textDocument/publishDiagnostics', params: { uri, diagnostics } })
}

const ITEMS = [
  { label: 'Println', kind: 3, detail: 'func(a ...any) (n int, err error)', insertText: 'Println(${1})', insertTextFormat: 2, sortText: '0001' },
  { label: 'Printf', kind: 3, detail: 'func(format string, a ...any) (n int, err error)', insertText: 'Printf(${1})', insertTextFormat: 2, sortText: '0002' },
  { label: 'Sprintf', kind: 3, detail: 'func(format string, a ...any) string', insertText: 'Sprintf(${1})', insertTextFormat: 2, sortText: '0003' },
  { label: 'Errorf', kind: 3, detail: 'func(format string, a ...any) error', insertText: 'Errorf(${1})', insertTextFormat: 2, sortText: '0004' },
]

function handle(m: Msg) {
  switch (m.method) {
    case 'initialize':
      rootUri = m.params?.rootUri ?? ''
      send({
        id: m.id,
        result: {
          capabilities: {
            positionEncoding: 'utf-16',
            textDocumentSync: { openClose: true, change: 2, save: true },
            completionProvider: { triggerCharacters: ['.'], resolveProvider: true },
            hoverProvider: true,
            definitionProvider: true,
          },
          serverInfo: { name: 'fake-lsp' },
        },
      })
      return
    case 'textDocument/didOpen':
      if (process.env.FAKE_LSP_CRASH_ON_OPEN === '1') process.exit(1)
      docs.set(m.params.textDocument.uri, m.params.textDocument.text)
      publish(m.params.textDocument.uri)
      return
    case 'textDocument/didChange': {
      const uri = m.params.textDocument.uri
      let text = docs.get(uri) ?? ''
      for (const c of m.params.contentChanges) {
        if (!c.range) {
          text = c.text
        } else {
          const a = offsetAt(text, c.range.start)
          const b = offsetAt(text, c.range.end)
          text = text.slice(0, a) + c.text + text.slice(b)
        }
      }
      docs.set(uri, text)
      publish(uri)
      return
    }
    case 'textDocument/completion':
      send({ id: m.id, result: { isIncomplete: false, items: ITEMS } })
      return
    case 'completionItem/resolve':
      send({
        id: m.id,
        result: {
          ...m.params,
          documentation: {
            kind: 'markdown',
            value: `${m.params.label} formats using the default formats.\n\n\`\`\`go\nfmt.${m.params.label}("hi")\n\`\`\``,
          },
        },
      })
      return
    case 'textDocument/hover':
      send({
        id: m.id,
        result: { contents: { kind: 'markdown', value: '```go\nfunc main()\n```\n\nmain is the entry point of the program.' } },
      })
      return
    case 'textDocument/definition':
      send({
        id: m.id,
        result: {
          uri: `${rootUri.replace(/\/$/, '')}/internal/tree/node.go`,
          range: { start: { line: 10, character: 5 }, end: { line: 10, character: 14 } },
        },
      })
      return
    case 'shutdown':
      send({ id: m.id, result: null })
      return
    case 'exit':
      process.exit(0)
    default:
      if (m.id !== undefined && m.method) send({ id: m.id, result: null })
  }
}

let buf = Buffer.alloc(0)
for await (const chunk of Bun.stdin.stream()) {
  buf = Buffer.concat([buf, Buffer.from(chunk)])
  for (;;) {
    const end = buf.indexOf('\r\n\r\n')
    if (end < 0) break
    const header = buf.subarray(0, end).toString()
    const len = Number(/Content-Length:\s*(\d+)/i.exec(header)?.[1] ?? 0)
    if (buf.length < end + 4 + len) break
    const body = buf.subarray(end + 4, end + 4 + len).toString('utf8')
    buf = buf.subarray(end + 4 + len)
    handle(JSON.parse(body))
  }
}
