## ADDED Requirements

### Requirement: Forge text rendered safely
The app SHALL render MR/PR descriptions and comments as the forge does, HTML included, through
an allow-list. It MUST remove anything that can run code (script and iframe elements, event
handler attributes, `javascript:` URLs, inline styles), and links SHALL open in the browser.
The window SHALL enforce a content security policy that allows images from https and the
local plan page in a frame.

#### Scenario: A review-bot comment
- **WHEN** a thread's comment is CodeRabbit HTML with a hidden `<!-- -->` note, an icon `<img>` and a `<details>` section
- **THEN** the note is not shown, the icon shows, and the section is folded with its summary

#### Scenario: A comment with a script
- **WHEN** a comment contains `<script>`, `<img onerror=…>` or a `javascript:` link
- **THEN** none of them is in the rendered page

### Requirement: Window chrome and readability
The header SHALL drag the window, and a double-click on it SHALL zoom the window, while its
buttons and fields keep working. ⌘+, ⌘− and ⌘0 SHALL scale the whole window, and the level
SHALL be kept across restarts. The app SHALL follow the system's light or dark appearance.
Body text SHALL be at least 14 px and no text smaller than 12 px.

#### Scenario: Drag by the header
- **WHEN** the user presses on an empty part of the header and moves the pointer
- **THEN** the window moves, and a click on a view tab still switches the view

#### Scenario: Zoom is remembered
- **WHEN** the user presses ⌘+ twice and restarts the app
- **THEN** the window opens at the same scale
