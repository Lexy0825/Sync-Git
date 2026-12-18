# Contributing

Thanks for stopping by. gsync is a small Rust CLI by a student learning Rust,
contributions and honest feedback are both welcome.

## Where to talk

- Bugs: open an issue with your Windows version, the command you ran and the
  relevant lines from `%APPDATA%\gsync\logs\gsync.log`.
- Questions, ideas and feedback on the CLI design: use Discussions, Q&A for
  questions and Ideas for proposals.
- Code feedback: if a piece of code reads like C written with Rust syntax,
  say so in Discussions or in a pull request. That is exactly the feedback
  this project is looking for.

## Pull requests

- Run `cargo test` before opening a PR, all tests must pass.
- Keep the CLI text in English.
- One change per PR, with a short explanation of why.
- gsync never commits or pushes to GitHub and never stores tokens. Changes
  that break those two rules will not be merged.

## Safety model

The core promise: local work is never overwritten without a full snapshot
first, and the tool always says what it discarded and how to restore it.
Any change touching sync or snapshot code needs a test covering that path.
