# Watra Browser guide

[Overview](README.md) · [Roadmap](TODO.md) · [Development](#development) · [Updates](#macos-updates)

A Rust desktop browser built with GPUI and prebuilt Chromium Embedded Framework (CEF) binaries.

## Workspace

- `watra-engine-api`: engine-neutral browser session contract.
- `watra-core`: application logic and runtime engine selection.
- `watra-engine-cef`: CEF adapter for navigation and session state.
- `watra-desktop`: GPUI application and platform-specific browser host.

The shared engine API and application core are designed to work across operating systems and rendering engines. The current desktop host is macOS-only; Windows and Linux hosts have not been implemented. AppKit integration lives under `apps/watra-desktop/src/platform/macos`.

The desktop shell currently supports multiple CEF-backed tabs, tab switching, tab closing, and a local new-tab page with a small set of shortcuts. Each tab owns an independent CEF browser so its page state remains available when switching tabs.

## External links

Watra declares support for HTTP and HTTPS links on macOS. With one Space, an incoming link opens in a new tab. With multiple Spaces, choose a destination for each link or cancel. The picker shows the origin and marks private Spaces. Links containing embedded credentials are rejected. Watra leaves the system default browser unchanged.

For a local test, pass web links after `--` to the desktop executable. This uses the same queue and Space picker as incoming macOS links.

## Second window

Press **Command-N** in the main window to move the active tab to a separate window without reloading it. In Split View, the other pane stays in the main window. If the Space has just one tab, Watra creates a new tab in the main window.

The second window holds one live tab. Its title shows the site origin and Space. Select that tab in the main window or close the second window to bring the tab back. Moving another tab replaces the one in the second window. Switching Spaces returns the detached tab to its original Space.

**Command-Shift-W** closes the front window. While a second window is open, closing the main window hides it until the second window closes. **Command-Q** quits Watra. Regular Spaces restore both window frames and the detached tab after a restart. Private tabs stay out of session snapshots.

## Adaptive toolbar

The toolbar follows the dominant CSS background at the top of the active web page. Hover over the toolbar to reveal the address field. Press Cmd-S to collapse the sidebar and extend the same background behind the window controls. Images, video and gradients may differ from their underlying CSS color.

## Tabs and shortcuts

Pinned tabs appear as favicon tiles at the top of the sidebar and survive restarts. Use **Command-Shift-D** to pin or unpin the active tab, or right-click a tile to unpin it. When the active pinned tab is away from its original address, its tile shows a return arrow unless it has an audio or video player. During playback or pause, the favicon stays in place and **Command-Option-R** still returns to the pinned address. Click the arrow or press **Command-Option-R** to return. Entering an address outside a pinned tab's host opens a regular tab instead of replacing the pinned shortcut. Settings provide sections for tabs, spaces, privacy, shortcuts, and application details; the browser uses the system language when a translation is available and falls back to English.

Use **Control-Tab** or **Control-Shift-Tab** to cycle through tabs in the active space. Use **Command-1** through **Command-8** to jump to a position in sidebar order, with pinned tabs first. **Command-9** jumps to the last tab. **Command-Shift-T** reopens the most recently closed web page from that space; the last 20 closed pages per space survive restarts.

Click the equalizer next to a tab or pinned favicon to show its playback controls at the bottom of the sidebar. The bars move during playback unless Reduce Motion is on. Switch tabs to browse while keeping the player available. Click another equalizer to control that tab, or click the same one again or **×** to hide the panel without stopping playback.

Use **Command-Shift-M** or **Watra → Toggle Tab Mute** to change the current tab's audio. Click the speaker on a muted row or pinned tile to unmute that tab, including when another tab is selected.

Use **Watra → Close Other Unpinned Tabs** to keep the current tab and pinned tabs in the selected space. Up to 20 closed web pages remain available in that space's tab search.

Press **Escape** to close an empty New Tab when another tab is open in the current space.

Use **Command-Shift-A** to find open and recently closed tabs in the current space. When the search is empty, the most recently used open tabs appear first. Use the arrow keys to select a result and press **Return** to switch to it or reopen it. As you type in the regular address editor (**Command-L**), matching open tabs and recent visits from the current space appear below the web action. Press **Control-Return** to switch directly to the top matching open tab.

Choose Google (the default), DuckDuckGo or Bing under **Settings → General**. The address editor shows the provider for searches. The choice applies to all Spaces, including **Paste and Go**. Web addresses still open directly.

Use **Command-Plus** (or **Command-=**), **Command-Minus** and **Command-0** to zoom in, zoom out or reset. Pages on the same host in one Space share their zoom level. Regular Spaces remember it across restarts.

Full-screen video uses the display containing the page. Press **Escape** to restore the previous window and Split View layout.

Right-click a page and choose **Inspect Element** to open DevTools at that point. In Split View, the clicked pane determines which page opens in DevTools.

Use **Command-F** to find text on the current page. Use **Command-G** and **Command-Shift-G** to move between matches, or **Escape** to close the search field. Switching tabs or loading a different document clears the search.

Use **Command-Option-Up/Down** to reorder the active tab within its pinned or unpinned group. In **Settings → Tabs**, turn on **New tabs at top** to place new and reopened tabs before the other unpinned tabs in the current space.

In **Settings → Tabs**, turn on **Show tabs at the top** for a horizontal tab strip. Watra remembers this layout across restarts. The sidebar remains available for managing spaces.

Use **Command-Shift-F** to enter or leave Focus Mode. The address and exit buttons remain available above the page, and leaving Focus Mode restores your tab layout and sidebar.

When the active tab scrolls out of sight, click its icon beside **New Tab** to bring it back into view. Each space keeps its sidebar scroll position while Watra is open.

Right-click a web link and choose **Open Link in Background Tab** to open it in the source space.
Choose **Navigation → Open Current Page in New Tab** to open the current web address in a regular tab in the same space. The new tab starts with its own Back and Forward history.

Use **Command-Shift-C** to copy the current page URL or **Command-Option-Shift-C** to copy a Markdown link with the page title.

Choose **Watra → Copy Space Tabs as Markdown** to copy the current space name and its open web tabs as a list in sidebar order.

Use **Command-[** or **Command-]** to move through a tab's live navigation history and **Command-R** to reload. **Navigation → Paste and Go or Search** opens a clipboard address or searches for clipboard text in the active space.

## Spaces and session recovery

The desktop app saves regular Spaces, each space's open tabs and active tab, its icon and color theme, and the selected space to a private application data directory. The centered icon dock at the bottom of the sidebar switches spaces; hover over an icon to see its name, right-click it to edit its appearance or close the space, and use `+` at the right to add one. On restart the app loads the selected page first and creates other CEF browsers when their tabs or spaces are selected. Session snapshots are stored under `~/Library/Application Support/Watra` on macOS, `%LOCALAPPDATA%\Watra` on Windows, and the XDG data directory on Linux.

On macOS Watra restores a tab's saved main-document scroll position when the same web address loads after restart or renderer recovery. Watra can wait briefly for the page to finish laying out its content. Form contents and Back and Forward entries are still limited to the running session.

On macOS, use **Command-Option-N** to create a space and **Command-Option-Left/Right** to switch between spaces. When the sidebar is hidden, the arrows beside the current space icon switch spaces from the toolbar.

Open a space's sidebar menu and choose **Rename…** to give it a name. The name is saved together with the space's appearance and tabs.

Each regular Space has its own persistent CEF request context and cache directory. Cookies, local storage, and site sign-ins stay within that space; switching spaces restores its own tabs and web session. The profile-local history database also filters visits by space.

If a page's renderer stops, its tab offers **Reload page** to retry using the same space's web session.

If Watra cannot open the saved profile and starts a temporary session, it shows a notice in the sidebar. Each temporary space keeps its site data in memory until Watra exits.

If an automatic session save fails, Watra shows a notice while it retries.

## Private Spaces

Choose **Watra → New Private Space** or press **Command-Shift-N**. Look for **Private** in the address bar. Each private Space starts with a separate in-memory website session, including cookies, storage and permissions. Switching to another Space keeps the private tabs open.

Right-click the Space icon in the sidebar and choose **Close Space** to discard that session. Quitting Watra ends all private Spaces. Restarting restores regular Spaces only, even after a forced stop. At least one regular Space stays open.

Private visits stay out of history, address suggestions, archives and recently closed tabs. Bookmarks are unavailable in private Spaces. Files you download remain where you saved them. Private browsing does not hide traffic from websites or your network operator.

## History

Completed web page loads are recorded in a profile-local SQLite history database. Use **Command-Y** for the current space's history or **Command-Shift-Y** for visits recorded by the current tab, including visits from previous runs. Both actions are available from the Watra menu. Selecting a visit navigates in that window's space, even if another space has since become active. **Command-click** or middle-click a visit to open it in a new tab in that space. Restoring a tab does not create a new visit. History stays on this device.

Select **Refresh** to reload visits for the Space or tab named in the window. **Remove** deletes just one visit, even if you visited the same address several times.

Choose **Clear…**, select the last hour, 24 hours, 7 days or all time, then confirm. The range covers matching visits beyond the 100 displayed rows. The window keeps its original scope when you switch Spaces. History suggestions update immediately. Open tabs, recently closed tabs, bookmarks and site sign-ins stay intact.

## Blocked requests

Right-click the shield in the address bar to see blocked destinations and request counts for the current site in this Space. The menu shows the total and lists the most frequently blocked destinations first. Use the checked menu item or left-click the shield to toggle filtering and reload. When exceptions exist, choose **Remove exception in this Space** and a domain to restore filtering. Only the current site reloads if it matches the selected domain. Counts span tabs and reloads for the same host. Each Space keeps up to 64 recently blocked sites in memory. Choose **Entire Space** to see totals across these sites. Counts disappear on exit. Reset counts for a site or the entire Space without changing filtering exceptions.

## Site data

Open **Settings → Privacy & data** and check the Space name before making a change. **Show sites** combines cookie domains, offline storage and addresses from the current page and the last 200 visits. Cookie counts are per domain. The offline list uses a temporary read-only snapshot of Chromium's storage index when available. It can miss partitioned storage and recently changed data. Reopen a missing address and refresh the list to select it.

- **Clear…** beside an address removes cookies and offline data such as IndexedDB, Cache Storage and local files for that origin. Cookies can be shared across ports and related subdomains. Open pages can store data again.
- **Clear HTTP cache…** affects the whole selected Space. It leaves sign-ins and offline storage intact.
- **Clear Space data…** signs out every account in that Space and removes its site data after the browser engine stops on the next normal quit. Cancel the request in the same panel before quitting. A forced stop before shutdown discards the request.

These controls leave other Spaces, tabs, bookmarks and browsing history intact. Clearing history alone keeps site data.

## Site permissions

### Camera and microphone

Watra asks before sharing a camera or microphone with the active page. Check the origin and Space in the dialog. **Allow once** covers only this request. A stream can continue until the site stops it or the document closes. **Deny** refuses the request. Neither choice is saved.

Only top-level HTTPS pages and local loopback test pages can request access. Embedded frames, screen capture and background tabs are refused. Navigating to a new document cancels an outstanding request. If macOS blocks access, check Watra under **System Settings → Privacy & Security → Camera** or **Microphone**.

### Location and notifications

When prompted, check the site origin and Space. **Allow** and **Deny** save the decision for that origin in this Space. **Not now** dismisses the request without saving a choice. To let a site ask again, open **Settings → Permissions** and select **Reset** next to the relevant decision. Switch Spaces to manage another account.

A site with location permission can delegate access to embedded content. Chromium can attribute a delegated request to the top-level site. Watra declines new location prompts when it detects frames from another origin or frames whose origin it cannot verify. This also affects requests from the main page while those frames are present. Previously saved grants still apply until reset.

If macOS restricts access, check **System Settings → Privacy & Security → Location Services** or **System Settings → Notifications**. Granting a website permission does not change system settings.

## Development

Run the macOS application with:

```sh
./script/run-watra.sh
```

The development launcher uses a separate `Development` profile and Chromium's mock keychain to avoid a macOS Keychain password prompt after each ad-hoc-signed rebuild. Its cookies are not protected by the macOS Keychain, so use this profile only for local testing. Run `./script/run-watra.sh --normal-profile` to use the regular profile and Keychain-backed cookie storage.

GPUI compiles its Metal shaders at runtime in this development build, so building Watra does not require the optional Xcode Metal Toolchain component.

Run workspace checks with:

```sh
python3 -B -m unittest discover -s script
cargo fmt --all --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

CI tests the engine API and core on macOS, Linux, and Windows. The desktop host currently builds only on macOS.

Run the CEF crash-recovery smoke test on macOS with:

```sh
./script/build_and_run.sh --build-fixture
python3 script/smoke-session-recovery.py target/apps.noindex/watra-fixture/watra-desktop.app --all
python3 script/smoke-session-recovery.py target/apps.noindex/watra-fixture/watra-desktop.app --live-opfs
```

Run this test in an isolated macOS session. Watra blocks activation before GPUI starts and checks for activation or visible windows at startup and every 50 ms during the test. Sampling can miss shorter changes. The test requests a hidden window in an isolated debug profile, rejects older bundles without background fixture support, runs against a localhost fixture and forcibly stops only the instances it launches. It checks both cookie types after 2 seconds and also requires local storage recovery after 8 and 20 seconds. A second space opens the same origin to check for isolation.

- Use `--private-spaces` to check two in-memory Spaces against a regular account after a clean quit and a forced restart.
- Use `--split-accounts` to stop the work account's renderer and restart Watra. Check the work account and both personal Split View panes for the original cookies, local storage, OPFS, Cache Storage and IndexedDB data.
- Use `--site-data` to verify sign-ins, local storage, OPFS, IndexedDB and Cache Storage across two Spaces and a second site. The HTTP cache test also checks that clearing one Space leaves the other intact.
- Use `--http-cache`, `--opfs`, `--indexed-db`, or `--service-worker` to test recovery and isolation for the HTTP cache, origin-private files (OPFS), IndexedDB, or service workers and Cache Storage.
- The `--opfs` check also reloads a page during an exclusive write. The new document must read the last committed data and acquire a fresh write lock without restarting Watra.
- Use `--split-opfs` to race two Split View panes for one exclusive file lock. Both panes must see the winning write after restart, and a different space must see no file.
- Use `--all` to run the default recovery cases and all checks except `--live-opfs`.
- Run `--live-opfs` separately to test overlapping exclusive writes to the same OPFS filename across spaces. It stops the browser or a single renderer and checks that a surviving page can finish its write. After restart it checks the restored space and verifies that each file contains only its last committed data. It also crashes a renderer in the foreground and then in the background. In each case it selects the affected space, reloads the tab and checks that it can read and replace its last committed file while the other space still holds its own lock. The test sends Space and reload commands to the child process over standard input. It requires no keyboard event permissions.
- Use `--delay 1 --cookies-only` to probe the first checkpoint after navigation.
- Use `--invalid-snapshots` or `--duplicate-tab` to check recovery from damaged sessions and conflicting tab identities. Use `--checkpoint-retry` to simulate a failed save.
- Use `--storage-retry` to check recovery when a space's cache becomes available again, or `--temporary-profile` to check the in-memory fallback.
- Use `--profile-lock` to verify exclusive access to a profile and reopening it after a forced stop.
- Use `--profile-files` to check handling of linked files and non-regular snapshot entries.
- Use `--zoom` to check zoom isolation across hosts and Spaces, persistence after restart and reset.
- Use `--popup` to check unsolicited popup blocking, then verify popup cookie recovery in the opener's space and check that popup visits are absent from the opener tab's history.
- Use `--navigation` to check recovery after redirects, same-document address changes, and a failed destination that later comes back online.
- Use `--history-titles` to check that reloading an address keeps each visit's title in the original space and tab.
- Use `--renderer-crash` to stop a fixture renderer and check tab recovery and cookie isolation after restart.
- Use `--tab-scroll` to check that tabs at the same address restore their own scroll positions across two spaces.

## CEF

The adapter pins `cef 156.2.0`, which provides bindings for CEF 156.0.14. CEF binaries are fetched by the Rust package as needed; Chromium source code is not required. The desktop app embeds CEF as a native child view and bundles the framework, resources, and helper applications.

## Local macOS installer

Run `bash script/local_installer.sh` on an Apple silicon Mac with the same build tools as the release workflow. Set `SPARKLE_PUBLIC_KEY` to the verified Watra update public key and set `APPLE_APPLICATION` to the Developer ID Application identity name. The optional first argument selects the output directory. The default is `target/dist`.

This command builds a signed DMG and a SHA-256 checksum. It does not publish an update or submit anything for notarization. Use the release workflow for distribution. Local builds use the workspace version, so the feed must offer a higher version for Sparkle to upgrade them.

Development and test bundles use fixed paths under `target/apps.noindex`. Installer staging directories are temporary. Keep the installed copy in `/Applications`.

Run `python3 -B script/smoke-installer.py path/to/local.dmg` only with a trusted local build. Quit the test window with Cmd-Q after the cookie check. The script mounts the image read-only and copies the app temporarily and uses a disposable development profile with Chromium's mock keychain. It tests HTTP cookies and clean shutdown. Test Sparkle and real Keychain access separately with a signed installation in a normal macOS user session. Running a regular profile with a redirected home can trigger a missing Keychain prompt.

## macOS updates

A push to main runs the release workflow for Apple Silicon. The first release
uses the workspace version. Subsequent releases increment the latest merged
vX.Y.Z patch unless the workspace version is higher. Release notes use commit
subjects since the previous tag. Retrying the same revision keeps its version.

Before the first release, run `bash script/sparkle.sh` and use
`target/sparkle/bin/generate_keys --account ioxtec.watra.release` on a trusted
Mac. Store the public key in the GitHub Actions variable `SPARKLE_PUBLIC_KEY`
and the matching private key in the Actions secret `SPARKLE_PRIVATE_KEY`.
Keep a secure backup and retain the same key across releases. The public
GitHub Releases feed and ZIP must be accessible without authentication.

Open the DMG and drag **Watra.app** onto the **Applications** shortcut.
Eject the disk image, then launch **/Applications/Watra.app**. The ZIP is used by Sparkle.

To replace a previous PKG installation, quit Watra and choose **Replace** in Finder.
macOS may request administrator approval for this migration. Open the installed copy
and verify the version before moving any older copy in your home folder to the Trash.
Both copies use the same profile. A managed or read-only installation may still
require authorization for updates.

Starting with 0.7.5, click **Update** next to the offered version to install
the signed update and restart Watra. A manual check still asks whether to
install the version it finds. A different version requires a fresh decision.
The updater in the version you are leaving handles the upgrade.
 Sparkle checks every six hours and allows
manual checks from **… → Check for Updates** or the Watra menu. The **Update** button above the Space dock appears only when Sparkle finds a newer version. Development profiles skip the updater.
Sparkle signatures protect updates. The [release workflow](script/APPLE_RELEASE.md) requires Developer ID signing and Apple notarization. Local builds and earlier releases may lack notarization. Test installation and profile recovery across
two builds before distributing to users.
