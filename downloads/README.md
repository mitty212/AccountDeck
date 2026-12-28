# Windows downloads

AccountDeck 0.6.2 for Windows x64 runs without an installer or administrator access. It requires Microsoft Edge WebView2.

- [AccountDeck.exe](https://github.com/mitty212/AccountDeck/raw/refs/heads/main/downloads/AccountDeck.exe) is the standalone executable.
- [AccountDeck-portable.zip](https://github.com/mitty212/AccountDeck/raw/refs/heads/main/downloads/AccountDeck-portable.zip) includes the executable, guide, licenses, and validation record.
- [AccountDeck-source.zip](https://github.com/mitty212/AccountDeck/raw/refs/heads/main/downloads/AccountDeck-source.zip) includes the source, build resources, and tests.
- [SHA256SUMS.txt](SHA256SUMS.txt) lists checksums for all three downloads.

In Mass Download, choose a profile under Settings and progress for, then click Refresh status to verify sign-in and reload available store and warehouse names. See the [changelog](../CHANGELOG.md) and [validation record](../qa/VALIDATION.md).

To upgrade, close AccountDeck and replace the executable in its current writable folder. Keep the existing `AccountDeck-data` folder beside it to retain profiles and logins.

Verify the executable in PowerShell.

```powershell
Get-FileHash .\AccountDeck.exe -Algorithm SHA256
```
