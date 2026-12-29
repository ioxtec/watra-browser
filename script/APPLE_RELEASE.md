# Apple distribution

Use a GitHub-hosted macOS runner. Restrict the `apple-release` environment to the branch `main` only. Protect changes to release scripts and workflows as signing-authority changes. Keep signing credentials outside the checkout.

Environment secrets:

- `APPLE_TEAM_ID` — Developer ID team.
- `APPLE_P12_BASE64`, `APPLE_P12_PASSWORD` — base64 of a password-protected PKCS#12 containing exactly the application's Developer ID Application and Developer ID Installer identities, and its password.
- `APPLE_KEY_BASE64`, `APPLE_KEY_ID`, `APPLE_ISSUER_ID` — base64 of a dedicated App Store Connect team API private key, its key ID and issuer UUID.

The release job imports identities into a temporary keychain, signs nested code before the outer bundle and submits the app to Apple. After acceptance it staples and checks the app, packages it, signs and notarizes the installer, then rebuilds the ZIP. Sparkle signs only the final ZIP. Missing credentials, rejection, timeout or failed validation stop publication. Review the submission ID in Actions and inspect rejected submissions with `xcrun notarytool log` using the same team. Retry the main workflow after fixing the issue. Local archive builds do not need release secrets.

## Verify an upgrade before installation

Keep the release ZIP and its matching `appcast.xml` together. From the repository root, run the following against a trusted copy of the previous release.

```sh
python3 script/verify_upgrade.py /Applications/Watra.app target/dist/Watra-0.2.2-macOS-arm64.zip
```

Substitute the candidate ZIP filename. The verifier uses the older app's public key to check the Sparkle feed and ZIP signatures. It also checks the version increase, download URL and file length without installing the update.

On a clean Apple silicon test account, check Gatekeeper acceptance of the PKG and the installed app. Verify that About shows the expected version. On a separate test account with the previous build, sign in to two test accounts on the same site in different Spaces, open distinct tabs and quit normally. Reopen Watra and use the update command. After Sparkle relaunches the app, check the version, selected Space, tabs and sign-ins. Repeat after quitting and reopening. Use disposable accounts and record the source and destination versions.
