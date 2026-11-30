// Shared helpers for the tuistory end-to-end suite.
import { launchTerminal, type Session } from 'tuistory'
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, rmSync, existsSync, unlinkSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, dirname, resolve } from 'node:path'

export const BIN = resolve(import.meta.dir, '../target/debug/qd')
export const STARTUP = 5000
export const STEP = 2000

export type Files = Record<string, string>

export interface RepoSpec {
  /** Files committed as HEAD. */
  head: Files
  /** Working-tree overwrites of committed files. */
  modify?: Files
  /** New, untracked files. */
  add?: Files
  /** Committed files removed from the working tree. */
  delete?: string[]
  /** Skip the initial commit (empty repo with no HEAD). */
  noCommit?: boolean
}

export interface Repo {
  dir: string
  path(rel: string): string
  write(rel: string, content: string): void
  read(rel: string): string
  remove(rel: string): void
  git(...args: string[]): string
  cleanup(): void
}

function run(cmd: string[], cwd: string): string {
  const p = Bun.spawnSync(cmd, {
    cwd,
    env: {
      ...process.env,
      GIT_AUTHOR_NAME: 'qd-test',
      GIT_AUTHOR_EMAIL: 'qd@test.invalid',
      GIT_COMMITTER_NAME: 'qd-test',
      GIT_COMMITTER_EMAIL: 'qd@test.invalid',
      GIT_CONFIG_NOSYSTEM: '1',
    },
  })
  if (p.exitCode !== 0) {
    throw new Error(`${cmd.join(' ')} failed: ${p.stderr.toString()}`)
  }
  return p.stdout.toString()
}

export function makeRepo(spec: RepoSpec = defaultFixture()): Repo {
  const dir = mkdtempSync(join(tmpdir(), 'qd-repo-'))
  const write = (rel: string, content: string) => {
    const p = join(dir, rel)
    mkdirSync(dirname(p), { recursive: true })
    writeFileSync(p, content)
  }
  const git = (...args: string[]) => run(['git', ...args], dir)
  git('init', '-q', '-b', 'main')
  git('config', 'user.name', 'qd-test')
  git('config', 'user.email', 'qd@test.invalid')
  git('config', 'commit.gpgsign', 'false')
  for (const [rel, content] of Object.entries(spec.head)) write(rel, content)
  if (!spec.noCommit) {
    git('add', '-A')
    git('commit', '-q', '-m', 'initial')
  }
  for (const [rel, content] of Object.entries(spec.modify ?? {})) write(rel, content)
  for (const [rel, content] of Object.entries(spec.add ?? {})) write(rel, content)
  for (const rel of spec.delete ?? []) unlinkSync(join(dir, rel))
  return {
    dir,
    path: (rel) => join(dir, rel),
    write,
    read: (rel) => readFileSync(join(dir, rel), 'utf8'),
    remove: (rel) => {
      const p = join(dir, rel)
      if (existsSync(p)) unlinkSync(p)
    },
    git,
    cleanup: () => rmSync(dir, { recursive: true, force: true }),
  }
}

export interface Xdg {
  config: string
  state: string
  home: string
  writeConfig(toml: string): void
  cleanup(): void
}

export function makeXdg(): Xdg {
  const base = mkdtempSync(join(tmpdir(), 'qd-xdg-'))
  const x = {
    config: join(base, 'config'),
    state: join(base, 'state'),
    home: join(base, 'home'),
    writeConfig(toml: string) {
      mkdirSync(join(x.config, 'quickdiff'), { recursive: true })
      writeFileSync(join(x.config, 'quickdiff', 'config.toml'), toml)
    },
    cleanup: () => rmSync(base, { recursive: true, force: true }),
  }
  for (const d of [x.config, x.state, x.home]) mkdirSync(d, { recursive: true })
  return x
}

export interface LaunchOpts {
  args?: string[]
  cols?: number
  rows?: number
  /** Leave LSP on (tests about LSP). */
  lsp?: boolean
  xdg?: Xdg
  cwd?: string
  env?: Record<string, string>
}

export interface App {
  s: Session
  xdg: Xdg
  close(): void
}

export async function launch(repo: Repo | null, opts: LaunchOpts = {}): Promise<App> {
  const ownXdg = !opts.xdg
  const xdg = opts.xdg ?? makeXdg()
  const args = [...(opts.args ?? [])]
  if (!opts.lsp) args.push('--no-lsp')
  const s = await launchTerminal({
    command: BIN,
    args,
    cols: opts.cols ?? 120,
    rows: opts.rows ?? 40,
    cwd: opts.cwd ?? repo?.dir ?? tmpdir(),
    env: {
      PATH: process.env.PATH,
      TERM: 'xterm-256color',
      COLORTERM: 'truecolor',
      XDG_CONFIG_HOME: xdg.config,
      XDG_STATE_HOME: xdg.state,
      HOME: xdg.home,
      LANG: 'C.UTF-8',
      DISPLAY: '',
      WAYLAND_DISPLAY: '',
      ...(opts.env ?? {}),
    },
  })
  return {
    s,
    xdg,
    close() {
      try {
        s.close()
      } catch {}
      if (ownXdg) xdg.cleanup()
    },
  }
}

export async function screen(s: Session): Promise<string> {
  return (await s.text({ trimEnd: true })).trim()
}

/** Wait until `pred(screen)` holds. */
export async function waitFor(s: Session, pred: (t: string) => boolean, timeout = STEP): Promise<string> {
  return s.text({ waitFor: pred, timeout, trimEnd: true })
}

/** The last row of the screen (the bottom bar). */
export async function bottomBar(s: Session): Promise<string> {
  const lines = (await s.text()).split('\n')
  while (lines.length && lines[lines.length - 1].trim() === '') lines.pop()
  return lines[lines.length - 1] ?? ''
}

/** Raw escape sequences tuistory has no key name for. */
export const RAW = {
  ctrlSpace: '\x00',
  altLeft: '\x1b[1;3D',
  altRight: '\x1b[1;3C',
  ctrlShiftZ: '\x1b[122;6u',
}

// ---------------------------------------------------------------------------
// Default fixture: mirrors the prototype's sample project.
// ---------------------------------------------------------------------------

const MAIN_GO_HEAD = `package main

import (
	"fmt"
	"os"

	"example.com/quickdiff/internal/ui"
)

func main() {
	if err := ui.Run(os.Args[1:]); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
`

const MAIN_GO_WORK = `package main

import (
	"fmt"
	"os"

	"example.com/quickdiff/internal/ui"
)

func main() {
	args := os.Args[1:]
	if err := ui.Run(args); err != nil {
		fmt.Fprintln(os.Stderr, "quickdiff:", err)
		os.Exit(1)
	}
}
`

const TREE_GO_HEAD = `package tree

// Tree holds the file hierarchy for the repository.
type Tree struct {
	root  *Node
}

// New builds an empty tree.
func New() *Tree {
	return &Tree{root: &Node{}}
}

// Insert adds a path to the tree.
func (t *Tree) Insert(path string) {
	t.root.insert(splitPath(path))
}

// Walk visits every node depth first.
func (t *Tree) Walk(fn func(*Node)) {
	t.root.walk(fn)
}
`

const TREE_GO_WORK = `package tree

// Tree holds the file hierarchy for the repository.
type Tree struct {
	root  *Node
	cache []*Node
	dirty bool
}

// New builds an empty tree.
func New() *Tree {
	return &Tree{root: &Node{}, dirty: true}
}

// Insert adds a path to the tree.
func (t *Tree) Insert(path string) {
	t.root.insert(splitPath(path))
	t.dirty = true
}

// Walk visits every node depth first.
func (t *Tree) Walk(fn func(*Node)) {
	for _, n := range t.flat() {
		fn(n)
	}
}

func (t *Tree) flat() []*Node {
	if t.dirty {
		t.cache = t.cache[:0]
		t.root.walk(func(n *Node) { t.cache = append(t.cache, n) })
		t.dirty = false
	}
	return t.cache
}
`

const NODE_GO = `package tree

import "strings"

// Node is one entry in the tree.
type Node struct {
	Name     string
	Children []*Node
}

func splitPath(p string) []string {
	return strings.Split(p, "/")
}

func (n *Node) insert(parts []string) {
	if len(parts) == 0 {
		return
	}
	n.Children = append(n.Children, &Node{Name: parts[0]})
}

func (n *Node) walk(fn func(*Node)) {
	fn(n)
	for _, c := range n.Children {
		c.walk(fn)
	}
}
`

const TREE_TEST_GO = `package tree

import "testing"

func TestInsert(t *testing.T) {
	tr := New()
	tr.Insert("a/b.go")
	count := 0
	tr.Walk(func(*Node) { count++ })
	if count != 2 {
		t.Fatalf("got %d nodes", count)
	}
}
`

const PARSER_GO = `package diff

import "bufio"

// Parse reads unified diff output.
func Parse(r *bufio.Reader) ([]Hunk, error) {
	var hunks []Hunk
	for {
		line, err := r.ReadString('\\n')
		if err != nil {
			return hunks, nil
		}
		_ = line
	}
}
`

const HUNK_GO = `package diff

// Hunk is one block of changes.
type Hunk struct {
	OldStart, OldLen int
	NewStart, NewLen int
	Lines            []string
}
`

const STATUS_GO = `package git

// Status is the state of one file.
type Status int

const (
	Clean Status = iota
	Added
	Modified
	Deleted
)
`

const WATCH_GO = `package git

import "time"

// Debounce is how long the watcher waits.
const Debounce = 80 * time.Millisecond
`

const MODEL_GO_HEAD = `package ui

// Model is the app state.
type Model struct {
	width  int
	height int
}

func (m Model) Init() {}
`

const MODEL_GO_WORK = `package ui

// Model is the app state.
type Model struct {
	width  int
	height int
	focus  int
}

func (m Model) Init() {}
`

const KEYS_GO = `package ui

// Keys lists the key bindings.
var Keys = []string{"t", "f", "s", "n"}
`

const HELP_GO = `package ui

// Help renders the help screen.
func Help() string {
	return "help"
}
`

export const FIXTURE_HEAD: Files = {
  'cmd/quickdiff/main.go': MAIN_GO_HEAD,
  'internal/tree/tree.go': TREE_GO_HEAD,
  'internal/tree/node.go': NODE_GO,
  'internal/diff/parser.go': PARSER_GO,
  'internal/git/status.go': STATUS_GO,
  'internal/ui/model.go': MODEL_GO_HEAD,
  'internal/ui/keys.go': KEYS_GO,
  'internal/ui/help.go': HELP_GO,
  'go.mod': 'module example.com/quickdiff\n\ngo 1.22\n',
  'README.md': '# quickdiff\n\nA tiny git diff viewer.\n',
  Makefile: 'build:\n\tgo build ./...\n',
  '.gitignore': '/bin\n*.log\n',
}

export function defaultFixture(): RepoSpec {
  return {
    head: { ...FIXTURE_HEAD },
    modify: {
      'cmd/quickdiff/main.go': MAIN_GO_WORK,
      'internal/tree/tree.go': TREE_GO_WORK,
      'internal/ui/model.go': MODEL_GO_WORK,
    },
    add: {
      'internal/tree/tree_test.go': TREE_TEST_GO,
      'internal/diff/hunk.go': HUNK_GO,
      'internal/git/watch.go': WATCH_GO,
    },
    delete: ['internal/ui/help.go'],
  }
}

/** A 300-line file with two separated hunks (around lines 20 and 250). */
export function longFile(changed: boolean): string {
  const lines: string[] = ['package long', '']
  for (let i = 1; i <= 298; i++) {
    let l = `var v${i} = ${i}`
    if (changed && (i === 20 || i === 250)) l = `var v${i} = ${i * 1000} // changed`
    lines.push(l)
  }
  return lines.join('\n') + '\n'
}

/** Left (tree) and right (diff) halves of the screen, split at `divider`. */
/**
 * A screen line as terminal cells: two-column characters (the tree's emoji
 * icons) take two entries, so indexes match screen columns.
 */
export function cells(line: string): string[] {
  const out: string[] = []
  for (const ch of line) {
    out.push(ch)
    if (/\p{Emoji_Presentation}/u.test(ch)) out.push('')
  }
  return out
}

export function treePane(text: string, divider = 34): string[] {
  return text.split('\n').map((l) => cells(l).slice(0, divider).join(''))
}
export function diffPane(text: string, divider = 34): string[] {
  return text.split('\n').map((l) => cells(l).slice(divider + 1).join(''))
}
export function treeRow(text: string, name: string, divider = 34): string {
  return treePane(text, divider).find((l) => l.includes(name)) ?? ''
}

/** Assert `pred(screen)` holds for `ms` (polling); for negative checks. */
export async function expectStays(s: Session, pred: (t: string) => boolean, ms = 600): Promise<void> {
  const end = Date.now() + ms
  while (Date.now() < end) {
    const t = await s.text({ trimEnd: true, timeout: 100 })
    if (!pred(t)) throw new Error(`condition stopped holding; screen:\n${t}`)
  }
}

export const FAKE_LSP = resolve(import.meta.dir, 'fake-lsp.ts')

/** XDG dirs whose config points `[lsp.go]` at the fake server. */
export function fakeLspXdg(extra = ''): Xdg {
  const x = makeXdg()
  x.writeConfig(`[lsp.go]\ncommand = "bun"\nargs = [${JSON.stringify(FAKE_LSP)}]\n${extra}`)
  return x
}
