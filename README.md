# wapi

Windows 11 style API client for Linux (KDE Plasma 6 on Wayland first), built on
[`w11ui`](https://github.com/xhkzeroone/w11ui) + egui, with [`ureq`](https://crates.io/crates/ureq)
for HTTP and [QuickJS](https://crates.io/crates/rquickjs) for scripts. Like the other w11ui apps,
every open project (a folder of requests) is a tab in the title bar. The binary is `wapi`; the
app calls itself *API Client*.

![A project with groups, a draft, a GET with its JSON answer](docs/screenshots/main.png)

| POST with a Bearer token and a JSON body | Scripts: save the token, run tests |
| --- | --- |
| ![POST](docs/screenshots/post.png) | ![Scripts](docs/screenshots/scripts.png) |
| **A curl command pasted into the URL bar** | **History of sent requests** |
| ![curl](docs/screenshots/curl.png) | ![History](docs/screenshots/history.png) |
| **Environments (dev, prod)** | **Vietnamese interface** |
| ![Environments](docs/screenshots/env.png) | ![Vietnamese](docs/screenshots/vietnamese.png) |

```sh
git clone --recursive https://github.com/xhkzeroone/wapi.git   # w11ui is a submodule
cd wapi
cargo run --release -- examples/shop-api
./install.sh                     # install for this user (~/.local/bin/wapi, menu entry, icon)
```

In an existing clone, `git submodule update --init` fetches `w11ui/`.

Command line: `wapi [FOLDER | FILE.req.json]…`. A folder opens as a project tab; a request file
opens its project and selects it. When a window is already open, they open in it as new tabs
(single instance, through `w11ui::instance`). That window is brought to the front; when it cannot be (on Wayland, started without an activation token, e.g. from a terminal), a new window opens instead. `wapi --new-window` always opens a new window.

## Try it

`examples/` holds a small project and a server to send it to (Python 3, no packages, listens on
127.0.0.1 only):

```sh
python3 examples/demo-server.py        # dev on :8765, prod on :8766
wapi examples/shop-api
```

Send *auth › Đăng nhập* first: its script stores the token that *orders › Tạo đơn* needs.

## Features
- **Projects are folders.** Open a folder (Ctrl+O, the `+` next to the tabs, or the command
  line) and the sidebar lists its requests: one `*.req.json` file per request, subfolders are
  groups. The folder is read again when it changes (every few seconds, F5 at once); edits not
  saved yet are kept.
- **Requests**: method, URL, query parameters (a table, kept in step with the URL), headers,
  auth (Bearer, Basic), body (JSON with colours, a *Format* button and a check, plain text,
  form). Checkboxes turn a parameter or header off without deleting it.
- **Variables**: `{{name}}` anywhere in the URL, parameters, headers, auth and body. They are
  coloured, show their value on hover, and the status bar shows the URL as it will be sent or the
  names that have no value.
- **Environments**: `env/dev.json`, `env/prod.json` … are flat JSON objects of variables. Pick
  one at the top right; a name containing *prod* is shown in red. Edit or add one from the same
  menu.
- **Sending** happens on a background thread with a timeout (30 s by default), so the window
  never freezes. Ctrl+Enter sends, Esc cancels.
- **Response**: status, time and size; the body as a JSON tree with colours and folding
  (right-click a value to copy it or its path, like `$.orders[1].total`), or as text; headers;
  the raw answer. Big bodies are folded and drawn lazily.
- **Pre-request and post-response scripts** in JavaScript, with a Postman-like `pm` (see
  below). Results appear in a *Tests* (or *Console*) tab next to the response.
- **curl**: paste a curl command into the URL bar and it becomes the request (method, headers,
  auth, body, query). *Request › Import curl* (Ctrl+I) does it in a new draft. The terminal button
  next to *Send* copies the request as a curl command (Ctrl+Shift+C), with the variables
  filled in.
- **Drafts**: Ctrl+N makes a request that is not a file yet; *Save* asks for a name and a group.
- **History** (Ctrl+H): the last 300 requests sent, with status and time; click one to look at
  that send again: its request in a draft, and the answer it got then (body, headers, and in Raw
  the request as it went on the wire, variables replaced). Answers are kept up to 1 MB each.
- Find a request by name or URL (Ctrl+P), rename (F2), duplicate (Ctrl+D), delete (to the
  Trash), show in the file manager.
- Several projects in tabs, several windows; each window gets its projects, environment and
  unsaved edits back the next time.
- English and Vietnamese, following the system language or picked in *View › Language*.
- Popups are real windows, the menu bar can go to Plasma's Global Menu, light and dark themes
  follow the system.

## Scripts

Every request has two scripts in its *Scripts* tab: **pre-request** runs before the request goes
(it can change it), **post-response** runs once the answer is in. They are modern JavaScript
(QuickJS), with the parts of Postman's `pm` that come up every day, so most Postman scripts work as
they are:

```js
// post-response of a login request
pm.test("Logged in", () => pm.response.to.have.status(200));
const body = pm.response.json();
pm.environment.set("token", body.token);   // used as {{token}} by the other requests
```

```js
// pre-request
pm.environment.set("requestId", Date.now());
pm.request.headers.upsert({ key: "X-Request-Id", value: pm.environment.get("requestId") });
```

| | |
| --- | --- |
| Variables | `pm.environment` / `pm.variables` / `pm.globals` / `pm.collectionVariables`: `get`, `set`, `unset`, `has`, `toObject`, `replaceIn` (one store) |
| Request (pre-request) | `pm.request.method`, `.url`, `.headers` (`get`, `add`, `upsert`, `remove`, `toObject`), `.body.raw` |
| Response | `pm.response.code`, `.status`, `.responseTime`, `.responseSize`, `.headers.get()`, `.text()`, `.json()` |
| Tests | `pm.test(name, fn)`, `pm.expect(x)` with `to.equal`, `eql`, `include`, `property`, `lengthOf`, `above`/`below`, `a("array")`, `match`, `oneOf`, `keys`, `ok`, `exist`, `empty`, `true`/`false`/`null`, `not` |
| Response checks | `pm.response.to.have.status(201)`, `.header(name[, value])`, `.jsonBody(key)`, `.body(text)`, `pm.response.to.be.ok` / `.success` / `.clientError` / `.notFound` … |
| Output | `console.log`, `info`, `warn`, `error` |

The buttons above the editor insert common lines (check 200, save a token, time limit …).

- **Where variables go.** A variable a script sets is kept by wapi for that project and
  environment and wins over the env file, but it is **never written into `env/*.json`**, so
  tokens do not end up in git. It lasts across restarts (in wapi's session file under
  `~/.local/share/wapi/`, in plain text). The environment menu shows how many there are and
  clears them.
- A pre-request script that throws stops the request; the error and its line are shown. A
  post-response script runs only when an answer came back.
- Each run gets a fresh engine, limited to 5 seconds and 64 MB; an endless loop is stopped.
  Scripts run on the send thread, never in the window's thread.
- Not there: `pm.sendRequest`, `require`, `setTimeout`/`async` waits, `pm.cookies`,
  `pm.visualizer`, collection- or folder-level scripts.

## Files

A project is a plain folder that works well with git:

```
shop-api/
├── env/
│   ├── dev.json            {"host": "http://127.0.0.1:8765", "password": "demo"}
│   └── prod.json
├── auth/
│   └── login.req.json
├── orders/
│   ├── create-order.req.json
│   └── cancel-order.req.json
└── users/
    └── get-user.req.json
```

```json
{
  "name": "Tạo đơn",
  "method": "POST",
  "url": "{{host}}/orders",
  "headers": [{ "key": "X-Trace-Id", "value": "demo-1" }],
  "auth": { "type": "bearer", "token": "{{token}}" },
  "body": { "type": "json", "text": "{\n  \"item\": \"Trà sen\",\n  \"qty\": 2\n}" },
  "scripts": { "pre": "…", "post": "…" }
}
```

Fields that are empty are left out; `"enabled": false` marks a parameter or header that is off.
New files get a name from the request name (`Tạo đơn` → `tao-don.req.json`). Files are written
atomically, with keys in a fixed order, so diffs stay small. Hidden folders, `node_modules`,
`target`, `vendor`, `dist` and `build` are skipped, four levels deep at most.

Settings and the list of recent projects are in `~/.config/wapi/settings.json`; history (the
answers in `history/`) and the session of each window in `~/.local/share/wapi/`.

## Shortcuts

| | |
| --- | --- |
| Ctrl+Enter / Esc | Send / cancel |
| Ctrl+S / Ctrl+Shift+S | Save / save all |
| Ctrl+N / Ctrl+D | New request (draft) / duplicate |
| Ctrl+P | Find a request |
| Ctrl+H | History |
| Ctrl+I / Ctrl+Shift+C | Import curl / copy as curl |
| F2 / F5 | Rename / read the folder again |
| Ctrl+O / Ctrl+W | Open a project / close it |
| Ctrl+Tab, Ctrl+PgDn / Ctrl+Shift+Tab, Ctrl+PgUp | Next / previous project tab |
| Ctrl+Shift+N / Ctrl+Shift+W | New window / close window |

## Design choices

- **Plain files, not a database or one big collection file**: one request per file means git
  shows which request changed, merges rarely conflict, and the files can be edited by hand or
  generated. Postman collections cannot be imported (yet).
- **`{{name}}` variables and flat env files**, the same syntax as Postman and most other
  clients, so requests and habits carry over.
- **Scripts in a real JavaScript engine** (QuickJS, built into the binary) rather than a
  small rule language, so existing Postman snippets work; the `pm` object is a thin layer written
  in JavaScript over JSON passed in and out, so the engine never touches the window or files.
- **No prompt on close**: unsaved edits are kept in the session and come back with the window.
- **rustls** with the Mozilla root certificates, so nothing depends on the system's OpenSSL.

Known limits: *Cancel* stops waiting at once, but the connection is closed only when the
timeout ends; `-F` (multipart) in a curl command becomes a urlencoded form; tabs cannot be
dragged between windows; no WebSocket, GraphQL or gRPC.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
