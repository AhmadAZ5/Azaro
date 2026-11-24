# Contributing to Azaro

Thank you for helping. Everyone is welcome, from first time contributors to experts.

## Ways to help

- **Report a bug.** Open an issue and include your system (Windows or Linux and version), the app and its version, the steps to repeat the problem, and what you expected. For speed or memory problems, say how much RAM the app used.
- **Suggest an idea.** Open an issue and describe the problem you want solved, not only the feature.
- **Improve the docs.** Fix typos, add examples, or translate. Arabic translations are very welcome.
- **Send code.** See below.

## Sending code

1. Fork the repository and create a branch with a clear name, for example `pdf-fix-xref-parsing`.
2. Make a small, focused change. One idea per pull request.
3. Test on Windows or Linux and say which one you used.
4. Open a pull request that explains what changed and why.

## Rules for the code

- **Light first.** A change must not raise RAM or battery use without a good reason. Say what it costs in the pull request.
- **Small dependencies.** Prefer writing it from scratch. Add a crate or library only for low level parts, and explain why.
- **Works on both systems.** Keep Windows and Linux specific code in the platform layer.
- **Clear code.** Short functions, simple names, comments only where the reason is not obvious.

## Safety

- Never upload private documents, passwords or API keys in issues, pull requests or test files.
- Sample files for testing (for example PDFs) must be ones you are allowed to share.

## License

By sending a contribution, you agree that it is released under the project's [MIT License](LICENSE).

## Be kind

Be respectful and patient. Disagree about ideas, never attack people. Help others learn.
