# Kalq Security Policy

## Reporting a vulnerability
**Do not open a public issue.** Use [GitHub’s private reporting form](https://github.com/meedzyy/kalq/security/advisories/new) ("Security" tab → "Report a vulnerability"). One person maintains Kalq, so a reply may take a week or more. Please give us up to 90 days to publish a fix before you share the details.

## Scope priorities
- Plugin sandbox escapes (WASM host, permission manifests)
- Code execution via opened projects, formulas or imported files
- Credential handling
- Exported HTML bundles (XSS, data leakage)

## Using the pre-alpha

Use test data and keep backups. Open trusted projects only. Kernels run local code.
Review data in exports, bundles and agent responses before sharing. Keep Studio’s
local URL private. Use the explicit `--read-only` option when connecting an agent.

Studio listens on `127.0.0.1` only. Its address carries a token for that session, and the program also hands that address to your browser as a command-line argument, so another user on the same computer may be able to see it in the list of running processes. Whoever has the token can use Studio's run-code feature, and Studio is read-write unless you start it with `--read-only`. Don't use Studio on a computer shared with people you don't trust.
