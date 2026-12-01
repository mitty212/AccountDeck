# Windows downloads

AccountDeck v0.4.0 for Windows x64. No installer or administrator access is required. Run from a writable folder and keep its generated `AccountDeck-data` folder to retain sessions. Requires Microsoft Edge WebView2.

- [AccountDeck.exe](https://github.com/mitty212/AccountDeck/raw/refs/heads/main/downloads/AccountDeck.exe): standalone executable.
- [AccountDeck-portable.zip](https://github.com/mitty212/AccountDeck/raw/refs/heads/main/downloads/AccountDeck-portable.zip): executable, guide, licenses, and validation record.
- [AccountDeck-source.zip](https://github.com/mitty212/AccountDeck/raw/refs/heads/main/downloads/AccountDeck-source.zip): source and developer tests, excluding executable downloads and local data.
- [SHA256SUMS.txt](SHA256SUMS.txt): SHA-256 checksums.

The executable SHA-256 is `62d93792c4e23434da1f5d2fe74e4bca0252dbf050c1764945ae7b1ef6eb8f27`. Twenty-two unit tests, eleven download-rule/notification checks, the existing integration suites, live Facebook sync, and process-restart persistence checks passed. The local four-profile repeated-click median improved from 30 ms to 11 ms. A repeated-PDF-download failure remains unresolved; see [known issues](../qa/KNOWN_ISSUES.md). See [validation](../qa/VALIDATION.md) for the tested scope and limits.

Close the old app and replace the executable, keeping the existing `AccountDeck-data` folder to retain profiles and logins.

Verify a downloaded file in PowerShell:

```powershell
Get-FileHash .\AccountDeck.exe -Algorithm SHA256
```
