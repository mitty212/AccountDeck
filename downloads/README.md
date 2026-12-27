# Windows downloads

AccountDeck 0.6.0 for Windows x64 runs without an installer or administrator access. It requires Microsoft Edge WebView2.

- [AccountDeck.exe](https://github.com/mitty212/AccountDeck/raw/refs/heads/main/downloads/AccountDeck.exe) is the standalone executable.
- [AccountDeck-portable.zip](https://github.com/mitty212/AccountDeck/raw/refs/heads/main/downloads/AccountDeck-portable.zip) includes the executable, guide, licenses, and validation record.
- [AccountDeck-source.zip](https://github.com/mitty212/AccountDeck/raw/refs/heads/main/downloads/AccountDeck-source.zip) includes the source, build resources, and tests.
- [SHA256SUMS.txt](SHA256SUMS.txt) lists checksums for all three downloads.

This version adds all five Lazada BMS reports to Mass Download, with profile and report checkboxes, warehouse lookup, scheduled runs, session checks, compiling progress, and filename-based folder routing. Choose Lazada BMS under Website in Mass Download after signing in to your seller profiles. See the [changelog](../CHANGELOG.md) and [validation record](../qa/VALIDATION.md).

To upgrade, close AccountDeck and replace the executable in its current writable folder. Keep the existing `AccountDeck-data` folder beside it to retain profiles and logins.

Verify the executable in PowerShell.

```powershell
Get-FileHash .\AccountDeck.exe -Algorithm SHA256
```
