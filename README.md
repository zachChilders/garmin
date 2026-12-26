# garmin

A replacement firmware for the Garmin Forerunner 245, written in Rust, and the tools to package it as a GCD update file the watch accepts.

The work is staged. See [docs/plan.md](docs/plan.md). Agents working on this repo must follow [docs/agents.md](docs/agents.md).

This repository contains no Garmin firmware. Tests that need the stock GCD files read them from the directory in `GCD_FIXTURES_DIR` and are skipped when it is unset.
