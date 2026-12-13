# Headless snapshots

Run `rih render --snapshot <file.png>` to render the built-in demo scene to PNG.
The command uses no display and the CLI snapshot renderer adds no dependencies.

Repeated renders of the same scene produce byte-identical PNG files on the same
machine. **Cross-OS pixel equality is NOT guaranteed.** Keep and compare snapshot
baselines per platform; do not use one operating system's pixels as the expected
baseline on another.
