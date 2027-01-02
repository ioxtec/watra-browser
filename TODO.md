# Watra roadmap

[Next milestones](#next-milestones) · [Browser guide](GUIDE.md) · [Release history](https://github.com/ioxtec/watra-browser/releases)

Watra lets people stay signed in to the same site with a different account in each Space. The goal for 1.0 is a dependable everyday browser on Apple silicon Macs.

Checked items describe what is implemented in the tagged source or verified on the current branch. Future versions are proposed targets. An open item can include work that still needs integration or verification.

Use patch releases for fixes and small features (0.7.1, 0.7.2). Reserve minor releases for substantial new capabilities and major releases for a significant leap in quality. Roadmap milestones can span multiple patch releases.

## 0.2.0 — Spaces and everyday browsing

### Spaces and sessions

- [x] Give each Space its own tabs, cookies, cache and site sign-ins. Customize its name, icon and colors.
- [x] Restore the selected Space and tab first. Load other tabs on demand and restore the scroll position for matching pages.
- [x] Recover from invalid session snapshots, warn about failed saves and offer a temporary session when the profile is unavailable.
- [x] Reload a failed renderer in the same Space. Test crash recovery and isolation for cookies, local storage, HTTP cache, IndexedDB and service workers.

### Tabs and layout

- [x] Pin, reorder, group, archive and restore tabs. Search open tabs and reopen up to 20 recently closed pages per Space.
- [x] Switch between vertical and horizontal tabs, preview tabs on hover and suspend idle background tabs after checking for activity.
- [x] Preview links with Peek, resize two pages in Split View and hide distractions in Focus Mode.
- [x] Customize toolbar controls, address alignment, tab density, transparency and themes. Darken sites with individual exceptions or use Terminal View.

### Browsing and media

- [x] Navigate or search Google from the address bar, switch to matching tabs, revisit recent pages and find text on a page.
- [x] Browse local history by Space or tab. Search, import and export Space bookmarks and copy tab lists as Markdown.
- [x] Choose a download destination, track progress and cancel transfers in the current Space.
- [x] Mute individual tabs, use Picture in Picture and show PDF and reading progress in the sidebar.
- [x] Open playback controls from a tab or pinned tile without navigating away or covering the tab list.
- [x] Block requests to a small built-in list of ad hosts with site exceptions per Space.
- [x] Add signed Sparkle updates and automate macOS release packaging.

## 0.2.1 — App identity

- [x] Introduce the campfire icon in the Dock and Finder.

## 0.2.2 — macOS distribution

- [x] Add Developer ID signing, notarization and validation for the app and installer before publishing the Sparkle update.

## Next milestones

### 0.2.3 — Recovery and upgrade checks

- [x] Integrate the Origin Private File System (OPFS) tests. Check interrupted writes, lock recovery and isolation when two Spaces use the same site.
- [x] Run the full recovery suite without stealing focus. Verify that a damaged profile cannot overwrite the last usable session.
- [x] Check the 0.2.2 installer and app with Gatekeeper. Verify the Sparkle feed and ZIP signatures with the keys from 0.2.0 and 0.2.1.
- [ ] Verify a clean install and a Sparkle upgrade on Apple silicon. Check version reporting, saved tabs and both accounts after relaunch.
- [x] Finish the illustrated README and move detailed shortcuts and setup instructions into the guide.

### 0.3.0 — Control over browsing data

- [x] Let users remove individual visits or clear history by time range in one Space. Refresh address suggestions immediately.
- [x] Show cookie domains, offline storage and recent sites. Explain sign-out scope before clearing cookies and offline data (including Cache Storage) for one origin or a whole Space.
- [x] Clear the HTTP cache independently for the selected Space. Allow canceling a full Space reset before quit.
- [x] Test with two accounts on the same site. After clearing one Space and restarting, the other must retain its session and offline files.

### 0.4.0 — Site permissions

- [x] Show the origin and Space for camera and microphone requests. Offer one-time access or denial and explain macOS privacy controls.
- [x] Show the origin and Space for location and notification requests. Support saved decisions and dismissal without saving.
- [x] List and revoke saved decisions per site and Space. Explain when macOS blocks access.
- [x] Test cross-origin requests, navigation during a prompt and two Spaces with conflicting decisions.

### 0.5.0 — Private Spaces

- [x] Let users deliberately open a clearly marked, temporary Space with separate in-memory site data.
- [x] Exclude private activity from persistent history, suggestions, archives, session restore and recently closed tabs.
- [x] Explain which downloaded files remain. Verify normal exit and forced restart with a regular Space still open.

### 0.6.0 — Everyday website compatibility

- [x] Offer a default search engine selector and show the selected provider in address suggestions.
- [x] Add page zoom controls with reset and remember zoom by site within each Space.
- [x] Test sign-in pop-ups, dialogs, file uploads and video using the Fullscreen API. Keep child windows in the originating Space and block unsolicited pop-ups.
- [x] Provide an Inspect Element action that opens DevTools for the intended page, including in Split View.
- [x] Expand full-screen video beyond the page pane to the entire display and restore the previous layout on exit.

### 0.7.0 — Links and windows

- [x] Register HTTP and HTTPS links with macOS and offer a Space picker when multiple Spaces are open.
- [ ] Verify cold and warm launches from another app with Watra selected as the default browser.
- [x] Open a second browser window and move tabs between windows of the same Space without reloading them.
- [x] Restore window layouts after restart and verify that closing one window preserves the others.
- [x] Add a Settings gear and a quick actions menu. Show Update only when Sparkle finds a newer version.

### 0.7.1 — Blocked requests

- [x] Show blocked domains and request counts for the current site in its Space. Keep recent counts in memory only.
- [x] Isolate installer smoke tests from the login Keychain and verify a local cookie round trip.

### 0.7.2 — Shield menu

- [x] Show the total, rank blocked domains by request count and toggle site filtering from the shield menu.

### 0.7.3 — Site exceptions

- [x] List and remove individual ad blocking exceptions for the active Space from the shield menu.

### 0.7.4 — Space blocking summary

- [x] Rank blocked destinations across recent sites in the active Space and reset its counts independently of filtering exceptions.

### 0.7.5 — Playback and updates

- [x] Install the offered application update and restart after one confirmation. Document user-owned ZIP installations.

### macOS distribution

- [x] Replace the PKG with a drag-to-Applications DMG and keep the signed ZIP for Sparkle.

### 0.8.0 — Content blocking and engine maintenance

- [ ] Expand blocking beyond the built-in hosts. Test new rules with per-site exceptions in separate Spaces.
- [ ] Validate filter updates and fall back to the last working rules if an update fails.
- [ ] Automate CEF version checks and run navigation, sandbox, media and Space isolation tests for each engine upgrade.

### 0.9.0 — Release candidate

- [ ] Measure startup, memory and tab switching with 10, 50 and 100 tabs. Check that suspension preserves active calls, playback, edits and downloads.
- [ ] Complete keyboard, VoiceOver and localization checks for browsing, permissions, recovery and settings.
- [ ] Review process isolation, profile access, third-party notices and update verification in the packaged app.
- [ ] Publish a compatibility matrix for media formats, DRM and extensions based on tested behavior.

### 1.0.0 — Stable macOS release

- [x] Add a recovery fixture for two accounts on the same origin with Split View in one Space and a renderer crash in the other.
- [ ] Pass a full daily-use scenario with two accounts, Split View, downloads, a renderer crash and a restart without losing or mixing Space data.
- [ ] Verify clean installation, upgrade from the release candidate and recovery from an interrupted update on every supported macOS version.
- [ ] Resolve release-blocking issues and publish the supported system requirements, known limitations and recovery instructions.

## Scope to evaluate

- [ ] Decide whether to support extensions and protected media after reviewing compatibility, licensing and isolation between Spaces.
- [ ] Evaluate Windows and Linux desktop hosts after macOS stabilization. Test native embedding, packaging and updates before assigning release versions.
