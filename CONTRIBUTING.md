# Contributing

How to write a plugin and send it in is in the [README](README.md).

## For maintainers

Any test with a modified pipeline is meaningless without review of the modifications. Review modifications to
`check.sh`, `build.sh`, and anything in `.github` before approving the run of a pull request.

KalaReach is built with one commit of this repository. After a change is merged into `main` and its check has
passed, use `scripts/plugins-sync.sh` in the [KalaReach repository](https://github.com/kalapowered/kalareach) to
incorporate it. Note that this requires the modules that the check built, which GitHub retains for 90 days.

Modifications to this repository are tested against the latest version of KalaReach in the `kalareach` workflow. If
the modification involves an interface change, it may fail there until KalaReach catches up.
