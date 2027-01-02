# Releasing

Sofya is an alpha, and each one is published by hand. [nightly.yml](../.github/workflows/nightly.yml) makes it of what main is at, if `just check` passes on
both systems, and leaves a draft that only those who can write here see. Nothing starts that by itself. Its files are also on the page of that run, where anybody with a
GitHub account can take them.

```sh
gh workflow run nightly.yml                                # an hour or so
gh release download v0.1.0-alpha.1 --dir try               # try them, on a Mac and on Linux
gh release edit v0.1.0-alpha.1 --draft=false --latest      # everybody has it from here on
```

Before the last one, open the draft on GitHub and write at its end what changed, for who uses it. It opens with which file is for which computer, and
only what an alpha asks of them goes above that, such as [to end their open shells](#what-was-released-is-out). The draft takes that part from
[Installing Sofya](install.md#which-file-do-i-download), so a change goes there. Its lines end only where a sentence does, since a release shows
each break.

- **The number** comes by itself: the version in `Cargo.toml`, and one more than the last alpha of it that was published. Inside the files it's only
  `0.1.0`, and `sofya --version` says the commit too.
- **It's the latest release, and isn't marked as a pre-release,** which GitHub leaves out of `releases/latest`. All links in
  [Installing Sofya](install.md) go there. Its name and its text say that it's an alpha.
- **You don't want the draft?** `gh release delete v0.1.0-alpha.1`, and the next one gets its number.
- **Only the last job, `draft`, failed?** Delete what it left, if anything, and `gh run rerun NUMBER --failed` goes on with the same files.

Something broke? The fix is in the next alpha. The files of one that is out are never replaced by others. If they do harm the whole release
goes, its number isn't used again, and the notes of the next one say why: `gh release delete v0.1.0-alpha.2`. Then
`gh release edit v0.1.0-alpha.1 --latest` has the links go to the one before.

Later, once an alpha has settled, the workflow will make one by itself each night. A stable release comes after that: the very files of a
build that somebody used for days with nothing broken, by `tools/release.sh`.

## What was released is out

Somebody has it installed, and [their shells keep the server they were born with](design.md). So what is in `wire` stays as it is, and a new message goes
after the others, in a new version: `just check` compares the `version*.bin` with those of each release. The oldest version that a build speaks stays at
1 too, or whoever goes back to an older app loses the way to newer shells.

That's how we work, and no promise. When old messages cost more than they're worth, a build may stop speaking them: `VERSIONS` begins after the newest
version of the releases that it leaves behind, and `just check` then lets their messages go. The app finds no way to the shells of those releases, which go on
out of reach. So the notes of that alpha, and of each one after it, begin with this: coming from that release or an older one, end your open shells before you
update.

## The key of the Mac's app

macOS ties what a user allowed to the certificate, so all builds have the same one: our own, that Apple doesn't know. Whoever has its key can make
an app that inherits those permissions. It's in two places: a private copy of whoever maintains this, since GitHub never shows a secret again, and
the environment `release` on GitHub, as `SOFYA_KEY` and `SOFYA_KEY_PASSWORD`.

- That environment gives them to a workflow on main and to no other branch. A pull request never runs with them, whoever sent it.
- Only the job `sign` asks for it. It gets the app from the job that built it, runs `tools/sign.sh`, and compiles nothing, so
  no build script of a dependency is ever in the same machine as the key. The job that may write to the releases never sees it.
- So whoever can put a commit in main can have it, and so can who may change that environment. What users really trust is the GitHub account that
  owns this, with its tokens and the machines that hold them: who has one of those needs no key to give everybody a bad file.

`install.sh` takes an app for a Mac only if this key signed it: its `root=` names the certificate, and `tools/sign.sh` reads it there too. That
doesn't stop those who can do what the points above leave open, and they can change `install.sh` too. `SHA256SUMS` only proves that a file came
whole, since it's made in the same run and is in the same place. [Installing Sofya](install.md#what-the-checks-prove) says this to who installs it.

Lost or stolen, it takes a new one. The new `install.sh` then refuses the releases before it, which have their own, and each user is asked for each
permission once more. If it was stolen, the release says so, and that each user has to take back what they allowed, or an app signed with the old one
still has it: `tccutil reset All io.github.luizomf.sofya-term`. To make one, where the environment comes first, since GitHub makes one with no rule
for a workflow that names it:

```sh
here=repos/luizomf/sofya-term/environments/release
gh api -X PUT $here --input - <<< '{"deployment_branch_policy":{"protected_branches":false,"custom_branch_policies":true}}'
gh api -X POST $here/deployment-branch-policies -f name=main -f type=branch
gh api $here/deployment-branch-policies --jq '.branch_policies[] | [.name, .type]'      # ["main","branch"] and nothing else

export SOFYA_KEY_PASSWORD=$(openssl rand -hex 32)       # keep it, and the file, where nobody else looks
tools/sign.sh new sofya.p12                             # the line that it says goes in tools/install.sh
base64 -i sofya.p12 | gh secret set SOFYA_KEY --env release
printf %s "$SOFYA_KEY_PASSWORD" | gh secret set SOFYA_KEY_PASSWORD --env release
```
