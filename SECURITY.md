# Security policy

## Supported versions

Only the latest release gets fixes.

## What counts as a vulnerability

`purga` removes files, so its main security property is that it removes nothing it should not. Report as a vulnerability:

- any path or command that passes the validator although its policy should refuse it;
- any way an item that is absent from the selection file gets removed;
- any way a definition file runs a command the built-in definitions do not run.

## Reporting

Report privately through [GitHub private vulnerability reporting](https://github.com/purga-dev/purga/security/advisories/new), not in a public issue. Include the definition or selection file and the command that reproduces it.
