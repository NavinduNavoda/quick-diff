// Milestone 2: navigation and views.
import { describe, test, expect, afterEach } from 'bun:test'
import {
  makeRepo,
  launch,
  screen,
  bottomBar,
  waitFor,
  treePane,
  diffPane,
  longFile,
  STARTUP,
  STEP,
  type App,
  type Repo,
  cells,
} from './helpers'

let app: App | null = null
let repo: Repo | null = null
afterEach(() => {
  app?.close()
  repo?.cleanup()
  app = null
  repo = null
})

/** First diff content row (just below the title), right of the divider. */
function firstDiffRow(text: string, divider = 34): string {
  return diffPane(text, divider)[2] ?? ''
}

function longRepo(): Repo {
  return makeRepo({
    head: { 'a/long.go': longFile(false), 'b/other.go': 'package other\n' },
    modify: { 'a/long.go': longFile(true), 'b/other.go': 'package other\n\nvar x = 1\n' },
  })
}

describe('m2 navigation', () => {
  test('n / N move through changed files and wrap', async () => {
    repo = makeRepo()
    app = await launch(repo)
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    await app.s.press('n')
    await app.s.waitForText('2/7 changed', { timeout: STEP })
    expect(await screen(app.s)).toContain('internal/diff/hunk.go  added')
    await app.s.press('N')
    await app.s.waitForText('1/7 changed', { timeout: STEP })
    await app.s.press('N')
    await app.s.waitForText('7/7 changed', { timeout: STEP })
    expect(await screen(app.s)).toContain('internal/ui/model.go  modified')
    await app.s.press('n')
    await app.s.waitForText('1/7 changed', { timeout: STEP })
  })

  test('an unchanged file shows "N changed"', async () => {
    repo = makeRepo()
    app = await launch(repo)
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    await app.s.press('end')
    await app.s.waitForText('README.md  unchanged', { timeout: STEP })
    const bar = await bottomBar(app.s)
    expect(bar).toMatch(/\s7 changed/)
    expect(bar).not.toMatch(/\d+\/7 changed/)
  })

  test('s switches to split view and back', async () => {
    repo = makeRepo()
    app = await launch(repo)
    await app.s.waitForText('unified [s]', { timeout: STARTUP })
    await app.s.press('s')
    const s = await app.s.waitForText('split [s]', { timeout: STEP })
    // old and new halves, each with their own line numbers
    expect(diffPane(s).join('\n')).toMatch(/11\s+−\s+if err := ui\.Run\(os\.Args\[1:\]\)\S*\s*│\s+11\s+\+\s+args := os\.Args\[1:\]/)
    await app.s.press('s')
    await app.s.waitForText('unified [s]', { timeout: STEP })
  })

  test('--hunks shows @@ headers', async () => {
    repo = makeRepo()
    app = await launch(repo, { args: ['--hunks'] })
    const s = await app.s.waitForText(/@@ -\d+,\d+ \+\d+,\d+ @@/, { timeout: STARTUP })
    expect(s).toContain('@@ -8,8 +8,9 @@')
    // context-only lines far from changes aren't shown
    expect(diffPane(s).join('\n')).not.toMatch(/^\s+1\s+1\s+package main/m)
  })

  test('] and ▼ go to the next hunk, then the next file, without paging', async () => {
    repo = longRepo()
    app = await launch(repo)
    let s = await app.s.waitForText('a/long.go  modified', { timeout: STARTUP })
    expect(firstDiffRow(s)).toMatch(/^\s+1\s+1\s+package long/)
    await app.s.press('tab')
    await app.s.press(']')
    // hunk 1: v20 is line 22; the hunk starts 3 context lines earlier
    s = await waitFor(app.s, (t) => /^\s+19\s+19\s+var v17 = 17/.test(firstDiffRow(t)))
    expect(firstDiffRow(s)).toMatch(/^\s+19\s+19\s+var v17/)
    await app.s.press(']')
    s = await waitFor(app.s, (t) => /^\s+249\s+249\s+var v247/.test(firstDiffRow(t)))
    // nothing in between was paged through
    expect(s).not.toMatch(/\b100\s+100\b/)
    await app.s.click('▼')
    s = await app.s.waitForText('b/other.go  modified', { timeout: STEP })
    expect(firstDiffRow(s)).toMatch(/^\s+1\s+1\s+package other/)
    // and back: [ goes to the previous file's last hunk
    await app.s.press('[')
    s = await app.s.waitForText('a/long.go  modified', { timeout: STEP })
    expect(firstDiffRow(s)).toMatch(/^\s+249\s+249\s+var v247/)
    await app.s.click('▲')
    s = await waitFor(app.s, (t) => /^\s+19\s+19\s+var v17/.test(firstDiffRow(t)))
  })

  test('f toggles changed only and hides clean files', async () => {
    repo = makeRepo()
    app = await launch(repo)
    await app.s.waitForText('Files  all [f]', { timeout: STARTUP })
    expect(treePane(await screen(app.s)).join('\n')).toContain('README.md')
    await app.s.press('f')
    const s = await app.s.waitForText('Files  changed only [f]', { timeout: STEP })
    const tree = treePane(s).join('\n')
    expect(tree).not.toContain('README.md')
    expect(tree).not.toContain('parser.go')
    expect(tree).toContain('main.go')
    expect(tree).toContain('help.go')
    await app.s.click('changed only [f]')
    await app.s.waitForText('Files  all [f]', { timeout: STEP })
  })

  test('changed only from an unchanged file selects the first changed file', async () => {
    repo = makeRepo()
    app = await launch(repo)
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    await app.s.press('end')
    await app.s.waitForText('README.md  unchanged', { timeout: STEP })
    await app.s.press('f')
    await app.s.waitForText('1/7 changed', { timeout: STEP })
    expect(await screen(app.s)).toContain('cmd/quickdiff/main.go  modified')
  })

  test('a directory lists its changed files and Enter opens one', async () => {
    repo = makeRepo()
    app = await launch(repo)
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    await app.s.press('j') // internal/
    const s = await app.s.waitForText('changed under this folder', { timeout: STEP })
    const diff = diffPane(s).join('\n')
    expect(diff).toMatch(/A {2}diff\/hunk\.go\s+\+\d+\s+−0/)
    expect(diff).toMatch(/D {2}ui\/help\.go/)
    expect(diff).toMatch(/M {2}tree\/tree\.go\s+\+16\s+−2/)
    await app.s.press('tab')
    await app.s.press('down')
    await app.s.press('enter')
    await app.s.waitForText('internal/git/watch.go  added', { timeout: STEP })
  })

  test('a directory with nothing changed says so', async () => {
    repo = makeRepo({
      head: { 'docs/a.md': 'a\n', 'src/b.go': 'package b\n' },
      modify: { 'src/b.go': 'package b\n\nvar x = 1\n' },
    })
    app = await launch(repo)
    await app.s.waitForText('1/1 changed', { timeout: STARTUP })
    await app.s.press('home') // docs/
    await app.s.waitForText('nothing changed under this folder', { timeout: STEP })
    expect(await bottomBar(app.s)).toMatch(/\s1 changed/)
  })

  test('← goes to the parent directory', async () => {
    repo = makeRepo()
    app = await launch(repo)
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    await app.s.click('parser.go')
    await app.s.press('left')
    const s = await app.s.waitForText('changed under this folder', { timeout: STEP })
    expect(s).toContain('internal/diff/')
  })

  test('narrow: tree hidden, t opens it as an overlay, opening a file closes it', async () => {
    repo = makeRepo()
    app = await launch(repo, { cols: 70, rows: 30 })
    let s = await app.s.waitForText('cmd/quickdiff/main.go  modified', { timeout: STARTUP })
    expect(s).not.toContain('Files  all')
    expect(await bottomBar(app.s)).toContain('▤')
    expect(await bottomBar(app.s)).not.toContain('⎇')
    expect(s).not.toContain('unified [s]')
    await app.s.press('t')
    s = await app.s.waitForText('Files  all [f]', { timeout: STEP })
    expect(await bottomBar(app.s)).toContain('◧')
    await app.s.press('j') // internal/
    await app.s.press('j') // internal/diff/
    await app.s.press('j') // hunk.go
    await app.s.press('enter')
    s = await app.s.waitForText('internal/diff/hunk.go  added', { timeout: STEP })
    expect(s).not.toContain('Files  all')
    // s is unavailable when narrow: stays unified
    await app.s.press('s')
    s = await screen(app.s)
    expect(s).not.toContain('split')
    expect(s).toMatch(/^\s+1\s+\+\s+package diff/m)
  })

  test('tiny: only the file name in the title, no old line numbers', async () => {
    repo = makeRepo()
    app = await launch(repo, { cols: 50, rows: 24 })
    const s = await app.s.waitForText('main.go  modified', { timeout: STARTUP })
    expect(s).not.toContain('cmd/quickdiff/main.go')
    expect(s).toMatch(/^\s+1\s+package main/m)
  })

  test('? shows the help overlay', async () => {
    repo = makeRepo()
    app = await launch(repo)
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    await app.s.press('?')
    const s = await app.s.waitForText('Key bindings', { timeout: STEP })
    expect(s).toContain('next / previous change')
    expect(s).toContain('╭')
    await app.s.press('esc')
    await waitFor(app.s, (t) => !t.includes('Key bindings'))
  })

  test('mouse: clicking a tree row selects it, clicking a folder toggles it', async () => {
    repo = makeRepo()
    app = await launch(repo)
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    await app.s.click('README.md')
    await app.s.waitForText('README.md  unchanged', { timeout: STEP })
    await app.s.click(/▾ quickdiff\//)
    await waitFor(app.s, (t) => treePane(t).some((l) => l.includes('▸ quickdiff/')))
    expect(treePane(await screen(app.s)).join('\n')).not.toContain('main.go')
    await app.s.click('◧')
    const s = await waitFor(app.s, (t) => !t.includes('Files  all'))
    expect(await bottomBar(app.s)).toContain('▤')
    expect(s).not.toContain('Files')
  })

  test('mouse wheel scrolls the diff', async () => {
    repo = longRepo()
    app = await launch(repo)
    await app.s.waitForText('a/long.go  modified', { timeout: STARTUP })
    await app.s.scrollDown(5, 80, 10)
    const s = await waitFor(app.s, (t) => /^\s+16\s+16\s/.test(firstDiffRow(t)))
    expect(firstDiffRow(s)).toMatch(/^\s+16\s+16\s+var v14/)
  })

  test('the scrollbar pages on click and scrolls on drag', async () => {
    repo = longRepo()
    app = await launch(repo)
    let s = await app.s.waitForText('a/long.go  modified', { timeout: STARTUP })
    const bar = (t: string) => t.split('\n').slice(2, 39).map((l) => cells(l)[119] ?? ' ').join('')
    expect(bar(s)).toMatch(/^█+│+$/)
    // click near the bottom of the track: one page down
    app.s.writeRaw('\x1b[<0;120;38M')
    app.s.writeRaw('\x1b[<0;120;38m')
    // 80% of 37 rows = 29; the first change's − row sits above, so line 29
    s = await waitFor(app.s, (t) => /^\s+29\s+29\s/.test(firstDiffRow(t)))
    // drag the thumb to the bottom: the end of the file
    const top = bar(s).indexOf('█') + 2 // 1-based row of the thumb
    app.s.writeRaw(`\x1b[<0;120;${top + 1}M`)
    app.s.writeRaw('\x1b[<32;120;38M')
    app.s.writeRaw('\x1b[<0;120;38m')
    s = await waitFor(app.s, (t) => t.includes('var v298 = 298'))
    expect(bar(s)).toMatch(/█$/)
  })

  test('dragging the divider resizes the tree', async () => {
    repo = makeRepo()
    app = await launch(repo)
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    // SGR mouse: press on the divider (col 35, 1-based), drag to col 46, release
    app.s.writeRaw('\x1b[<0;35;10M')
    app.s.writeRaw('\x1b[<32;46;10M')
    app.s.writeRaw('\x1b[<0;46;10m')
    const s = await waitFor(app.s, (t) => t.split('\n').some((l) => cells(l)[45] === '┴'))
    expect(cells(s.split('\n')[1])[45]).toBe('│')
  })
})
