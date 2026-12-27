# Working on wxread

One director coordinates work with `ringmaster` from a Rex pane. Everyone
works in the same directory on `main`. Keep work for later in GitHub issues.

If slimfit needs a mutant record, the director uses `ringmaster start` to
have a second agent pick from `slimfit check --mutants`. Run the picks and
record them before the gate.

Workers test their changes and commit by file. Use `ringmaster ask` for a
decision and `ringmaster done` to report. The director reviews the combined
diff, runs [`./gate.sh`](gate.sh) once and pushes `main` directly when green.
See [README.md](README.md) for owner-requested releases.
