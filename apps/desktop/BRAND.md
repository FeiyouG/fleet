# fleet: brand and interface guide

fleet runs a fleet of coding agents. The app should feel like the flight deck of that fleet:
dark, quiet, precise, and calm until something needs you. Nothing decorates. Everything
either tells you what your agents are doing or lets you act on it.

The tokens and components live in `src/index.css` and `src/components`. This guide says what
they mean and how to use them.

## 1. Principles

1. **Quiet until it matters.** The screen is neutral. Colour appears only for state, and the
   loudest colour (amber) means one thing: an agent is waiting for you.
2. **One primary action per screen.** It is the only filled button. Everything else is a
   quiet pill or a ghost button.
3. **Read first.** Text is 15 px, nothing is under 12 px, and the window scales with `⌘+`.
   Contrast beats subtlety.
4. **Same words as the terminal.** The status glyphs are the TUI's (`◆ ? ! ● ○ ✓ ✕`), so
   someone who knows one knows both.
5. **Sentence case, plain words.** No shouted labels, no jargon in the interface.
   "Needs you", "Connected", "Review plan".

## 2. Mark and wordmark

The mark is a lead ship with two wing ships in formation: one fleet, moving together. The
lead is solid; the wings sit back at 42% opacity, so it reads as one shape at 16 px.

| Use | Form |
|---|---|
| Title bar | Mark (19 px) + `fleet` in Geist Semibold, 16 px, tracking −3%, lowercase |
| App icon | Mark on a graphite squircle with a faint blue light from above and range rings (`src-tauri/icons/icon.svg`) |
| Empty states | Mark inside three faint range rings, like a quiet scope |

Rules: the mark is always one colour (the text colour, or white on the icon). Never recolour
the wings, never add a gradient to the in-app mark, never set the wordmark in capitals.
Clear space around it is at least half its height.

## 3. Colour

Two themes, chosen by macOS: **Deep space** (dark, the hero) and **Daylight** (light).
Components never use raw colours, only these names.

### Surfaces and text

| Token | Deep space | Daylight | Used for |
|---|---|---|---|
| `canvas` | `#0A0B0E` | `#F7F8FA` | The main area |
| `panel` | `#0D0F12` | `#F0F2F5` | Title bar, sidebar, status bar |
| `raised` | `#14161B` | `#FFFFFF` | Cards, chips, dialogs |
| `sunken` | `#07080A` | `#ECEEF2` | Inputs, code, diffs |
| `line` | white 7% | ink 8.5% | Hairlines |
| `line-strong` | white 13% | ink 15% | Input borders, hover |
| `ink` | `#ECEEF2` | `#0C0E12` | Primary text |
| `ink-2` | `#A2A8B3` | `#555B66` | Secondary text |
| `ink-3` | `#676D78` | `#8A909B` | Captions, timestamps, placeholders |
| `primary` | `#ECEEF2` | `#0C0E12` | The one filled button (text in `on-primary`) |

The main canvas carries `sky`: a very faint blue light from the top, like a lit console.

### State

| Token | Deep space | Daylight | Means |
|---|---|---|---|
| `signal` | `#F6B23E` | `#B86E00` | **Needs you.** Waiting on a plan, a question or a permission. Open threads. The only colour that glows |
| `scan` | `#68C5FF` | `#0A7FC2` | Working, running. Glows softly and breathes |
| `ok` | `#5CD69B` | `#18865A` | Ready, passed, resolved, connected |
| `bad` | `#FF6B74` | `#D13A45` | Failed, conflicts, destructive actions |
| `merged` | `#B39CFF` | `#7353DE` | Merged |
| `focus` | `#68C5FF` | `#2F7CF6` | Keyboard focus and the focused field's ring |

Rules: state colours colour the glyph, a dot or a short word, never a whole surface. The one
exception is the "waiting for you" banner, a 12% amber wash. Every state also has a glyph or
a word, so nothing depends on colour alone. States that are worth noting but do not need you
(modified files, reconnecting, a paused machine, a cut-short list) stay neutral (`ink-2`).
The terminal's ANSI yellow has its own token, `term-yellow`, and is used nowhere else.

## 4. Type

| Role | Face | Size / weight |
|---|---|---|
| Page title (task, review, machine) | Geist | 28 px Semibold, tracking −3% |
| Section title | Geist | 14 px Semibold |
| Body, rows, buttons | Geist | 15 px (rows 14.5 px) Regular / Medium |
| Secondary | Geist | 13–13.5 px |
| Captions, timestamps, counts | Geist, tabular figures | 12.5–13 px |
| Branches, paths, code, diffs | Geist Mono | 12.5–13.5 px |

Both faces are bundled (`@fontsource-variable/geist`, `…/geist-mono`, SIL Open Font
License), so the app needs no network to look right. Nothing is ever smaller than 12 px.
Labels are sentence case. Uppercase is not used.

## 5. Shape, space and depth

- **Grid:** 4 px. Page padding 32 px; card padding 16 px; rows 8–10 px vertical.
- **Radius:** rows 10 px, cards 14 px, dialogs 16 px, the palette 18 px. Buttons, chips,
  tabs-in-a-capsule and the message field are full pills.
- **Lines over shadows.** Cards are separated by a hairline, not a shadow. Only floating
  things (dialogs, the palette, toasts) cast a shadow, and it is deep and soft.
- **Overlays** dim the window to 55% and blur it 6 px.

## 6. Components

| Component | Shape |
|---|---|
| Title bar | Wordmark, the four views in a capsule (the active one is a raised pill), search on the right, then the one primary button "New task". The whole strip drags the window |
| View badge | Amber pill with the number of tasks that need you, on Agents only |
| Sidebar row | Glyph, name (14.5 px Medium), one line of context, age on the right. Selected = `select` wash, no border |
| Chips | A property of the thing on screen (state, agent, branch, review, machine). Quiet pills; clickable when they lead somewhere |
| Tabs | Text tabs with a 1.5 px ink underline for the active one |
| Status bar | The telemetry strip: counts per state (click one to filter), then the server link and when it last updated |
| Message field | A pill with a round send button inside it, ↵ sends, ⇧↵ adds a line |
| Thread | A card per thread: file and line, who wrote, "Open" in amber or "Resolved" in green. Resolved threads start folded; long bot comments start clipped with "Show more" |
| Diff | Two line-number columns, tinted added and removed lines, a five-square diffstat |

## 7. Motion

- 100–160 ms, ease-out. Things rise 6 px as they appear.
- One ambient animation only: a working agent's light breathes (2.2 s).
- Nothing moves when nothing changed.

## 8. Voice

Short, plain, specific. Say what happened and what the user can do.

| Instead of | Write |
|---|---|
| ACQUIRING SIGNAL | Connecting… |
| LINKED | Connected |
| Error: server version mismatch | Server on another version. Restart it |
| Submit | Launch, Review plan, Close task |

## 9. Do and don't

- Do keep one filled button per screen. Don't make every action a filled button.
- Do use amber only for "needs you". Don't use it for decoration, links or emphasis.
- Do show state with the glyph and a word. Don't rely on colour alone.
- Do use Geist Mono for anything a user might copy (branch, path, id). Don't use it for prose.
- Don't add gradients, glass or glow anywhere except the state lights, the sky light and the
  app icon.
