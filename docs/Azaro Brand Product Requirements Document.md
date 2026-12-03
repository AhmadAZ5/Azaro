# Azaro: Brand Product Requirements Document

Nov 28, 2026 · @Eng Awni

## 1. Brand overview

Azaro is Ahmad Al-Dalaeen's umbrella brand for free, open source apps that are built from scratch and made to use very little RAM and battery. Azaro Reader, a Rust PDF reader, is the first product.

- **Owner:** Ahmad Al-Dalaeen (nicknames AZ, MAZ, Ahmad AZ, Eng. Awni). Azaro is his own brand and project.
- **Mission:** build the everyday tools people open all day (reader, editor, terminal, player) as light, fast, clean programs that anyone can read, use and improve.
- **Promise:** free forever, open source, honest about limits, light on the machine.
- **Tagline in use:** Azaro by AZ.
- **Platforms:** Windows and Linux. The owner is moving gradually from Windows to Linux because of RAM and battery use.

## 2. Principles and audience

Every Azaro app is judged against the same five principles before it ships.

1. **Light first.** Low RAM, low battery, small download. Numbers are measured and published.
2. **Built from scratch.** The core of each app is written for it, with few and small dependencies.
3. **Free and open source.** MIT license, no ads, no accounts, no tracking.
4. **Both operating systems.** Windows and Linux builds from one codebase.
5. **Clear and kind.** Plain code, plain docs, friendly to new contributors.

**Audience**

- Students and developers on low RAM or older laptops, especially in Jordan and the Arabic speaking world.
- People moving from Windows to Linux who want familiar tools that do not drain the battery.
- Open source contributors who want a small, readable project to help with.

Tone of voice: short, direct and honest. Say what an app does not do yet.

## 3. Name, identity and naming rules

The name is Azaro. It was chosen from a short list of made up words that are easy to remember and echo the owner's AZ nickname, with a premium and clean feel.

**Naming rules for products**

- Pattern: Azaro plus a plain word for what the app does (Azaro Reader, Azaro Terminal). One exception is allowed when a pun is clearer, such as Azaroify.
- Folder names in the repo match the product name (Apps/Azaro Reader).
- Each product has a one line description that starts with what it replaces or improves.
- Cargo package names are lowercase with hyphens (azaro-reader, azaro-terminal). The shipped exe uses the product name: Azaro Reader.exe, Azaro Terminal.exe.

**Identity rules**

- Black and white first. Documents and files for the brand are black and white only, with no grey, colour or shading.
- No logo is fixed yet. A simple wordmark in a clean sans serif is the starting point.
- Written as Azaro, never AZARO or AzaRo, except in file names.

## 4. Product portfolio

Nine apps are planned and each has a folder and README in the repo. Only Azaro Reader is in development, so it comes first and sets the standard for the rest.

| App | What it is | Status |
| --- | --- | --- |
| Azaro Reader | Very light PDF and HTML reader and editor, replaces browser PDF viewing | Early development (parser done, renderer in progress) |
| Azaro Code | Light code editor | Idea |
| Azaro Terminal | Light terminal emulator | Idea |
| Azaro Repo | Light Git manager | Idea |
| Azaro Files | Light GUI file explorer | Planning |
| Azaro Media | Audio and video player | Idea |
| Azaro Video Editor | Light video editor | Idea |
| Azaro Distro | Lean Linux distribution for low RAM and battery | Idea |
| Azaroify | Light Spotify client. Each user brings their own Spotify Client ID and needs Premium | Idea |

**Rules for starting a new app**

- Finish the View tab of Azaro Reader before starting a second app.
- A new app starts only with a written PRD and a measured RAM target.
- Azaroify depends on Spotify developer rules (a developer mode app allows only a handful of users, so the bring your own Client ID design is required). Its name may need to change to follow Spotify brand rules.

## 5. Open source and community

Everyone is invited to help improve every app, and the repo already carries the files that make that possible.

| File | Purpose | Status |
| --- | --- | --- |
| LICENSE | MIT license, copyright 2026 Ahmad Al-Dalaeen | Written |
| README.md (root) | Azaro by AZ, table of apps, free and open source, help me improve it | Written |
| CONTRIBUTING.md | How to report bugs, suggest ideas, improve docs (Arabic translations welcome) and send code | Written |
| Apps/README.md | Index of all apps | Written |
| Apps/\<name>/README.md | Goals, status, principles, license and help sections per app | Written for all nine |

**Community rules**

- Code contributions keep apps light, keep dependencies small and build on both Windows and Linux.
- Contributors never upload private documents, passwords or API keys, including in bug reports.
- Contributions are accepted under the MIT license.
- Be kind. New contributors get a friendly answer.

**To switch on at launch:** GitHub Issues and Discussions, issue labels such as good first issue, and a short pull request template.

## 6. Online presence

GitHub is the home of the code and downloads. azaro.org is the front door and carries the portfolio.

| Channel | Role | Status |
| --- | --- | --- |
| GitHub: AhmadAZ5/Azaro | Monorepo with an Apps folder, issues, discussions, releases | Created by the owner. Initial commit, phase 1 parser and docs are in |
| azaro.org | Landing page: what Azaro is, the apps, download links, contributing | Domain ownership not verified by us. The README says coming soon |
| Portfolio | Ahmad Al-Dalaeen as the builder: about, projects, contact | Planned, to live on azaro.org or ahmadaz.com |
| GitHub Releases | Windows and Linux downloads for each app | Planned from the first usable Azaro Reader build |
| Social handles | X, Instagram, LinkedIn page | Availability not checked |

**Requirements for azaro.org**

- One static page, very light, no tracking, works without JavaScript.
- Sections: hero line (Azaro by AZ), the nine apps with status, download buttons that point to GitHub Releases, Help me improve it, About Ahmad Al-Dalaeen.
- Black and white design, in keeping with the identity rules.
- Arabic version of the landing page as a later item.

## 7. Legal and name risks

The name has not been cleared. Claude is not a lawyer, and the items below are things to check, not legal advice.

| Risk | What is known | What to do |
| --- | --- | --- |
| Existing trademark | A registered mark for AZARO exists in the US in other goods classes. The class of that older registration could not be confirmed | Search USPTO, WIPO and the Jordan trademark registry for software classes (9 and 42) before wide promotion |
| Similar names | Azara, Zaro, Aziro and Azarus are close in sound or spelling | Check for software products with those names and avoid confusing logos or taglines |
| Domains and handles | azaro.org is wanted. azaro.com, azaro.dev, GitHub handle, X, Instagram and LinkedIn were not verified | Owner confirms ownership or buys the domains and reserves the handles |
| Third party brand rules | Azaroify uses the Spotify name, which has brand and developer terms | Read Spotify design and developer terms, rename if needed |
| Open source licensing | MIT chosen for all apps. Crates used must be compatible | Keep a list of dependency licences in each app |

**Fallback names if Azaro fails:** Azel and Zaaz.

## 8. Roadmap, launch checklist and success measures

The brand grows one finished app at a time. Azaro Reader reaching a usable View tab is the gate for everything public.

**Roadmap**

1. Foundation: repo, README, LICENSE, CONTRIBUTING, app folders. Done.
2. Azaro Reader phases 1 to 3: parser, renderer, viewer within the RAM limits. In progress.
3. First public release of Azaro Reader on GitHub Releases, with azaro.org live.
4. Azaro Reader phases 4 to 6: annotations, editor, assistant.
5. Second app, chosen by need and measured against the same principles.

**Launch checklist**

- [ ] Verify azaro.org ownership and reserve azaro.com or azaro.dev if wanted
- [ ] Reserve the GitHub, X, Instagram and LinkedIn handles
- [ ] Run a trademark search for software classes (USPTO, WIPO, Jordan)
- [ ] Turn on GitHub Issues and Discussions, add labels and a pull request template
- [ ] Commit and push the Azaro Reader code and docs
- [ ] Build and publish the landing page on azaro.org
- [ ] Add the portfolio section for Ahmad Al-Dalaeen
- [ ] Publish the first Azaro Reader release for Windows and Linux
- [ ] Review Spotify terms before building Azaroify

**Success measures**

| Measure | Target |
| --- | --- |
| Azaro Reader private RAM with 15 PDFs open | 20 MB or less, published with each release |
| Apps with a measured RAM target and PRD before coding | All |
| Outside contributors with a merged change | First one within 3 months of the first release |
| Time for a new contributor to build the app | Under 15 minutes from a README |
