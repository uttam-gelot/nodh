# Security policy

nodh can delete source files (`--delete-source`, and `prune` and `restore` through
`nodh mcp --allow-destructive`). A bug that loses data is a security issue here.

## Report a problem

Do not open a public issue for:

- a way to lose or damage data: a deleted source file without a good copy, a restore
  that writes over the wrong files, a copy that verify accepts but is not correct.
- a way to make `nodh mcp` run a destructive tool without the approval step.
- a leaked secret, for example S3 credentials in a log or in the catalog.

Report it privately through
[GitHub private vulnerability reporting](https://github.com/uttam-gelot/nodh/security/advisories/new).
Include the nodh version (`nodh --version`), the macOS version, the drive format, and
the steps to reproduce.

You get a reply within 7 days. When a fix is released, the advisory gives credit to you
unless you ask for no credit.

## Supported versions

Only the latest release gets fixes.
