// Milestone 3: live watching.
import { describe, test, expect, afterEach } from 'bun:test'
import { makeRepo, launch, screen, bottomBar, waitFor, treeRow, treePane, expectStays, STARTUP, STEP, type App, type Repo } from './helpers'

let app: App | null = null
let repo: Repo | null = null
afterEach(() => {
  app?.close()
  repo?.cleanup()
  app = null
  repo = null
})

async function start(): Promise<App> {
  repo = makeRepo()
  app = await launch(repo)
  await app.s.waitForText('1/7 changed', { timeout: STARTUP })
  return app
}

describe('m3 watch', () => {
  test('appending to a clean file makes it M, updates counts and flashes', async () => {
    const a = await start()
    const before = await bottomBar(a.s)
    expect(treeRow(await screen(a.s), 'README.md')).toMatch(/README\.md\s*$/)
    repo!.write('README.md', repo!.read('README.md') + 'one more line\n')
    const s = await waitFor(a.s, (t) => /README\.md\s+M $/.test(treeRow(t, 'README.md')))
    expect(await bottomBar(a.s)).toContain('1/8 changed')
    expect(await bottomBar(a.s)).not.toBe(before)
    // the row flashes with accent_800 for a moment, then returns to normal
    const flash = await a.s.text({ only: { background: '#423a6a' } })
    expect(flash).toContain('README.md')
    expect(s).toContain('README.md')
  })

  test('the flash ends after about 1.6 s', async () => {
    const a = await start()
    repo!.write('go.mod', repo!.read('go.mod') + '\nrequire x v1\n')
    await waitFor(a.s, (t) => /go\.mod\s+M $/.test(treeRow(t, 'go.mod')))
    expect(await a.s.text({ only: { background: '#423a6a' } })).toContain('go.mod')
    const deadline = Date.now() + 3000
    let gone = false
    while (Date.now() < deadline && !gone) {
      await a.s.waitIdle({ timeout: 100 })
      gone = !(await a.s.text({ only: { background: '#423a6a' }, immediate: true })).includes('go.mod')
    }
    expect(gone).toBe(true)
  })

  test('creating a new file adds it with A', async () => {
    const a = await start()
    repo!.write('internal/git/remote.go', 'package git\n\n// Remote is a remote.\ntype Remote struct{}\n')
    await waitFor(a.s, (t) => /remote\.go\s+A $/.test(treeRow(t, 'remote.go')))
    expect(await bottomBar(a.s)).toContain('1/8 changed')
  })

  test('creating a file in a new directory adds the directory', async () => {
    const a = await start()
    repo!.write('pkg/util/strings.go', 'package util\n')
    await waitFor(a.s, (t) => /strings\.go\s+A $/.test(treeRow(t, 'strings.go')))
    expect(treeRow(await screen(a.s), 'pkg/')).toMatch(/▾ pkg\/\s+•1/)
  })

  test('deleting a tracked file makes it D; deleting an untracked one removes it', async () => {
    const a = await start()
    repo!.remove('internal/git/status.go')
    await waitFor(a.s, (t) => /status\.go\s+D $/.test(treeRow(t, 'status.go')))
    expect(await bottomBar(a.s)).toContain('1/8 changed')
    repo!.remove('internal/git/watch.go')
    await waitFor(a.s, (t) => !treePane(t).some((l) => l.includes('watch.go')))
    expect(await bottomBar(a.s)).toContain('1/7 changed')
  })

  test('a change inside a collapsed directory expands it', async () => {
    const a = await start()
    await a.s.click(/▾ cmd\//)
    await waitFor(a.s, (t) => treePane(t).some((l) => l.includes('▸ cmd/')))
    repo!.write('cmd/quickdiff/flags.go', 'package main\n')
    const s = await waitFor(a.s, (t) => treePane(t).some((l) => l.includes('flags.go')))
    expect(treeRow(s, 'cmd/')).toContain('▾ cmd/')
  })

  test('the open file updates live when it changes on disk', async () => {
    const a = await start()
    repo!.write('cmd/quickdiff/main.go', repo!.read('cmd/quickdiff/main.go') + '\n// tail comment\n')
    await a.s.waitForText('// tail comment', { timeout: STEP })
    expect(await screen(a.s)).toMatch(/\+5 −2/)
  })

  test('git commit -am makes committed files clean again', async () => {
    const a = await start()
    repo!.git('commit', '-q', '-am', 'from the test')
    await waitFor(a.s, (t) => /\s3 changed/.test(t.split('\n').filter(Boolean).pop() ?? ''), 5000)
    const s = await screen(a.s)
    expect(treeRow(s, 'main.go')).toMatch(/main\.go\s*$/)
    expect(treePane(s).join('\n')).not.toContain('help.go')
    expect(treeRow(s, 'tree_test.go')).toMatch(/tree_test\.go\s+A $/)
    expect(s).toContain('cmd/quickdiff/main.go  unchanged')
  })

  test('w pauses watching until it is pressed again', async () => {
    const a = await start()
    await a.s.press('w')
    await a.s.waitForText('watching paused', { timeout: STEP })
    repo!.write('README.md', repo!.read('README.md') + 'paused edit\n')
    await expectStays(a.s, (t) => !/README\.md\s+M $/.test(treeRow(t, 'README.md')), 800)
    await a.s.press('w')
    await a.s.waitForText('watching resumed', { timeout: STEP })
    await waitFor(a.s, (t) => /README\.md\s+M $/.test(treeRow(t, 'README.md')))
    // no permanent indicator: the toast goes away
    await waitFor(a.s, (t) => !t.includes('watching resumed'), 4000)
  })

  test('--no-watch ignores changes', async () => {
    repo = makeRepo()
    app = await launch(repo, { args: ['--no-watch'] })
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    repo.write('README.md', 'changed\n')
    await expectStays(app.s, (t) => !/README\.md\s+M $/.test(treeRow(t, 'README.md')), 800)
  })
})
