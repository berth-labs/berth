# Security policy

## Supported versions

Security fixes are provided for the latest released version of Berth. The project is pre-1.0, so please upgrade to the latest release before reporting an issue.

## Reporting a vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Use GitHub's private vulnerability reporting in the **Security** tab of [`berth-labs/berth`](https://github.com/berth-labs/berth/security/advisories/new), or start a private security advisory there. Include:

- a description of the issue and its impact;
- steps to reproduce or a minimal proof of concept;
- affected version(s) and macOS version;
- any relevant redacted logs or screenshots.

Never include real API keys, bearer tokens, credentials, private session transcripts or other personal data. Berth is local-first; its logs redact secrets, but please review anything you attach.

## Scope

Relevant areas include:

- secret exposure in the UI, logs, exports, crash output or MCP/skills catalogs;
- unexpected writes to source stores or harness configuration files;
- backup, rollback or restore behavior;
- path traversal or symlink handling in Context Files, skills and bundle extraction;
- privilege or sandbox escape through Tauri commands or the local UltraContext runtime;
- supply-chain or release integrity of the published app and Homebrew cask.

Third-party agent tools and UltraContext upstream issues should be reported to their respective projects unless Berth's integration is the cause. We aim to acknowledge reports within a few days and will coordinate disclosure with you.
