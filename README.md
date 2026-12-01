# Watra Browser

A Rust desktop browser built with GPUI and prebuilt Chromium Embedded Framework (CEF) binaries.

## Workspace

- `watra-engine-api`: engine-neutral browser session contract.
- `watra-core`: application logic and runtime engine selection.
- `watra-engine-cef`: CEF adapter for navigation and session state.
- `watra-desktop`: GPUI application and platform-specific browser host.

The shared engine API and application core are designed to work across operating systems and rendering engines. The current desktop host is macOS-only; Windows and Linux hosts have not been implemented. AppKit integration lives under `apps/watra-desktop/src/platform/macos`.

The desktop shell currently supports multiple CEF-backed tabs, tab switching, tab closing, and a local new-tab page with a small set of shortcuts. Each tab owns an independent CEF browser so its page state remains available when switching tabs.

Pinned tabs appear as favicon tiles at the top of the sidebar and survive restarts. Right-click a tile to unpin it. Entering an address outside a pinned tab's host opens a regular tab instead of replacing the pinned shortcut. Settings provide sections for tabs, spaces, privacy, shortcuts, and application details; the browser uses the system language when a translation is available and falls back to English.

Use **Control-Tab** or **Control-Shift-Tab** to cycle through tabs in the active space. **Command-Shift-T** reopens the most recently closed web page from that space; the last 20 closed pages per space survive restarts.

Use **Command-Shift-A** to search and switch between open tabs in the current space without sending the query to a search engine. The regular address editor (**Command-L**) also shows matching tabs below its navigation action. Use the arrow keys to select a result and press **Return** to open it.

The desktop app saves spaces, each space's open tabs and active tab, its icon and color theme, and the selected space to a private application data directory. The centered icon dock at the bottom of the sidebar switches spaces; hover over an icon to see its name, right-click it to edit its appearance or close the space, and use `+` at the right to add one. On restart the app loads the selected page first and creates other CEF browsers when their tabs or spaces are selected. Session snapshots are stored under `~/Library/Application Support/Watra` on macOS, `%LOCALAPPDATA%\Watra` on Windows, and the XDG data directory on Linux. Page scroll position, form contents, and back/forward entries are not yet restored.

On macOS, use **Command-Option-N** to create a space and **Command-Option-Left/Right** to switch between spaces.

Each space has its own persistent CEF request context and cache directory. Cookies, local storage, and site sign-ins stay within that space; switching spaces restores its own tabs and web session. The profile-local history database also filters visits by space.

Completed web page loads are recorded in a profile-local SQLite history database. Open the recent history window with **Command-Y** or the Watra menu. The window identifies its space; selecting a visit navigates in that space, even if another space has since become active. Restoring a tab does not create a new visit. History remains local; account synchronization is not implemented.

## Development

Run the macOS application with:

```sh
./script/run-watra.sh
```

The development launcher uses a separate `Development` profile and Chromium's mock keychain to avoid a macOS Keychain password prompt after each ad-hoc-signed rebuild. Its cookies are not protected by the macOS Keychain, so use this profile only for local testing. Run `./script/run-watra.sh --normal-profile` to use the regular profile and Keychain-backed cookie storage.

GPUI compiles its Metal shaders at runtime in this development build, so building Watra does not require the optional Xcode Metal Toolchain component.

Run workspace checks with:

```sh
cargo fmt --all --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

CI tests the engine API and core on macOS, Linux, and Windows. The desktop host currently builds only on macOS.

## CEF

The adapter pins `cef 156.2.0`, which provides bindings for CEF 156.0.14. CEF binaries are fetched by the Rust package as needed; Chromium source code is not required. The desktop app embeds CEF as a native child view and bundles the framework, resources, and helper applications.
