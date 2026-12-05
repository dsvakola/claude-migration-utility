# Privacy Policy: Claude Migration Utility

**Effective date:** 5 December 2026
**Publisher:** Vidyasagar Academy (https://vsa.edu.in/software/)

## Summary

Claude Migration Utility works entirely on your own computer. It does not collect, transmit or sell any personal data.

## What the application reads

To create a backup, the application reads files that belong to the Claude environment on your PC: the `.claude` folder and `.claude.json` in your user profile, the Claude Desktop configuration folder, the project folders you select, and a list of installed developer tools. It reads only what you choose in the backup screen.

## Where your data goes

- Backups are written only to the location you choose (for example a USB drive or a folder).
- The application has no analytics, telemetry, advertising or crash reporting.
- It makes no network connections of its own. The only exception is the optional installation of developer tools on the new PC, which uses Microsoft's winget to download those tools from their official sources, and only when you ask for it.
- The links in the About box open in your own browser or e-mail program only when you click them.

## Sign-in tokens and passwords

Sign-in tokens and API keys are excluded from backups by default. If you choose to include them, the backup is encrypted with a password that you set (AES-256-GCM with an Argon2id key). The password is never stored and cannot be recovered by Vidyasagar Academy.

## Changes to your PC during restore

Before any existing file is replaced during a restore, the application copies it to a dated rollback folder so the restore can be undone.

## Children's privacy

The application does not knowingly collect any information from anyone, including children.

## Changes to this policy

Updates will be published with new versions of the application and in its source repository.

## Contact

Vidyasagar Academy
E-mail: softinquiry@vsa.edu.in
Website: https://vsa.edu.in/software/
