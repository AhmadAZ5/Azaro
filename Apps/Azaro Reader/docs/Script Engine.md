# HTML Script Engine

Azaro Reader runs inline scripts in local HTML pages through its own JavaScript interpreter and page model, with no external browser or JS crate. If a page uses syntax or features outside this subset, or exceeds the safety limits, the Reader falls back to the plain HTML view and shows the reason in the status bar.

## Language subset

- Variables and scope: `var`, `let`, `const`, closures, destructuring, spread/rest, default parameters, arrow functions, `function`, `this`
- Control flow and expressions: `if`, `else`, `for`, `for..of`, `for..in`, `while`, `do..while`, `switch`, `try`, `catch`, `finally`, `throw`, ternary, optional chaining (`?.`), nullish coalescing (`??`), template literals
- Built-ins: `Object`, `Array`, typed arrays (`Uint8Array` and friends), `String`, `Number`, `Boolean`, `Math`, `Date`, `RegExp`, `Set`, `Map`, `JSON`, `Error`, `console`
- Not supported: `class`, `super`, `async`/`await`, generators (`yield`), `import`/`export`, `with`, `debugger`, labels, tagged templates, `eval`, `Function(...)`, object getters/setters

## Page model and layout

- DOM and CSS: element lookup (`getElementById`, `querySelector`, `querySelectorAll`, `getElementsByClassName`, `getElementsByTagName`), node creation/editing (`innerHTML`, `textContent`, `createElement`, `append`, `remove`, `classList`, `style`, `dataset`, attributes), CSS cascade and variables
- Events and controls: `addEventListener`, `removeEventListener`, `dispatchEvent`, `click`, `input`, `change`, `keydown`, `keyup`, `hashchange`, `DOMContentLoaded`, `load`; clickable buttons, checkboxes, radios, `<select>` lists, range sliders, text inputs, `<textarea>`, `#fragment` links, and `Alt+Left` history
- Graphics and timers: inline `<svg>` paths/shapes/transforms and `<canvas>` drawing via the live HTML layout engine, `setTimeout`, `setInterval`, `requestAnimationFrame`, `queueMicrotask`
- Persistence: per-page `localStorage` saved in the Reader data folder (capped at 1 MB per page)

## Safety and memory limits

- No files, network or processes: `fetch`, `XMLHttpRequest`, `WebSocket`, `Worker`, `FileReader`, `open`, `eval`, `Function(...)` and external `<script src>` are absent or refused
- Per-script caps (`Limits` in `src/script/interp.rs`): 40,000,000 steps, 2,000 ms per run, 8 MB script thread heap, 5 MB call stack (on an 8 MB thread stack), 2 MB max string, 1,000 active timers
- Page size cap: HTML files over 2 MB (`SRC_MAX`) open without scripts
- Whole-process RAM rule: scripted HTML stays under the 50 MB `MEM_LIMIT`; closing or switching tabs drops the script thread and frees its memory
