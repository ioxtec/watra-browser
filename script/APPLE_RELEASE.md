# Apple distribution

Use a GitHub-hosted macOS runner. Restrict the `apple-release` environment to the branch `main` only. Protect changes to release scripts and workflows as signing-authority changes. Keep signing credentials outside the checkout.

Environment secrets:

- `APPLE_TEAM_ID` — Developer ID team.
- `APPLE_P12_BASE64`, `APPLE_P12_PASSWORD` — base64 of a password-protected PKCS#12 containing one matching Developer ID Application identity, and its password.
- `APPLE_KEY_BASE64`, `APPLE_KEY_ID`, `APPLE_ISSUER_ID` — base64 of a dedicated App Store Connect team API private key, its key ID and issuer UUID.

The release job imports identities into a temporary keychain, signs nested code before the outer bundle and submits the app to Apple. After acceptance it staples and checks the app, builds a read-only DMG, signs and notarizes the disk image, then rebuilds the ZIP. Sparkle signs only the final ZIP. Missing credentials, rejection, timeout or failed validation stop publication. Review the submission ID in Actions and inspect rejected submissions with `xcrun notarytool log` using the same team. Retry the main workflow after fixing the issue. Local archive builds do not need release secrets.

## Verify an upgrade before installation

Keep the release ZIP and its matching `appcast.xml` together. From the repository root, run the following against a trusted copy of the previous release.

```sh
python3 script/verify_upgrade.py /Applications/Watra.app target/dist/Watra-0.2.2-macOS-arm64.zip
```

Substitute the candidate ZIP filename. The verifier uses the older app's public key to check the Sparkle feed and ZIP signatures. It also checks the version increase, download URL and file length without installing the update.

On a clean Apple silicon test account, check Gatekeeper acceptance of the DMG and the installed app. Drag Watra onto the Applications shortcut, eject the image and verify that the user owns the copy in `/Applications`. Verify that About shows the expected version. On a separate test account with the previous build, sign in to two test accounts on the same site in different Spaces, open distinct tabs and quit normally. Reopen Watra and use the update command. After Sparkle relaunches the app, check the version, selected Space, tabs and sign-ins. Repeat after quitting and reopening. Use disposable accounts and record the source and destination versions.

## Finder layout

The disk image uses `assets/Watra.dmg-layout` as its Finder metadata. To change
the icon positions, edit `script/dmg_layout.py` and regenerate the template with
`python3 script/dmg_layout.py` in an environment with `ds-store==1.3.1`.
Release builds need neither Finder automation nor Python packages to create the image.
The verifier mounts it without opening a window, copies the app to a temporary folder,
and checks its ownership, signature, files, executable bits and symlinks.
