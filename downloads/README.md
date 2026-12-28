# Windows downloads

AccountDeck 0.6.1 for Windows x64 runs without an installer or administrator access. It requires Microsoft Edge WebView2.

- [AccountDeck.exe](https://github.com/mitty212/AccountDeck/raw/refs/heads/main/downloads/AccountDeck.exe) is the standalone executable.
- [AccountDeck-portable.zip](https://github.com/mitty212/AccountDeck/raw/refs/heads/main/downloads/AccountDeck-portable.zip) includes the executable, guide, licenses, and validation record.
- [AccountDeck-source.zip](https://github.com/mitty212/AccountDeck/raw/refs/heads/main/downloads/AccountDeck-source.zip) includes the source, build resources, and tests.
- [SHA256SUMS.txt](SHA256SUMS.txt) lists checksums for all three downloads.

Open Mass Download and use the Download profiles dropdown to check multiple profiles. Up to three profiles download concurrently. This update also fixes shutdown session saving, persistent cookie storage, and recovery from older cookie backups. See the [changelog](../CHANGELOG.md) and [validation record](../qa/VALIDATION.md).

To upgrade, close AccountDeck and replace the executable in its current writable folder. Keep the existing `AccountDeck-data` folder beside it to retain profiles and logins.

Verify the executable in PowerShell.

```powershell
Get-FileHash .\AccountDeck.exe -Algorithm SHA256
```
