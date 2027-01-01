# Releasing

**Nightly** makes itself. Each night [nightly.yml](../.github/workflows/nightly.yml) looks at main. If it has something new and `just check`
passes on both systems, the tag `nightly` moves, and the files of its release are replaced. Nobody chooses a number or writes a note. When
something fails, last night's stays, and GitHub writes to who last changed the schedule.
It also stops the schedule after 60 days with no commit. By hand: `gh workflow run nightly.yml`. Did only the last job, `publish`, fail? Its files may
be half replaced, and a commit is never built twice: finish that same run, with `gh run rerun NUMBER --failed`.

**Stable** is a nightly that somebody used for days with nothing broken. Nothing is built again: its files are the very ones of that night.

```sh
sofya --version                            # sofya 0.1.0 (29bd557): the commit
$EDITOR notes.md                           # a few lines, for who uses it: what changed
tools/release.sh 29bd557 notes.md --dry-run
tools/release.sh 29bd557 notes.md          # v0.1.0, with every system's file in it
```

Then main takes the next number, in `Cargo.toml` (`cargo check` writes it in `Cargo.lock` too), and until it does the nightly stops and says so. It has to be before and not
after, because the number is inside the files: the nightlies between 0.1.0 and 0.2.0 already say 0.2.0. GitHub keeps the files of a night for
90 days; for an older commit there is no release.

Something broke in a stable one? The fix is in the next night, and `tools/release.sh` makes that a release as soon as somebody tried it. The files of
a release are never replaced by others. If they do harm they're deleted, and its notes say why: `gh release delete-asset v0.1.0 FILE`.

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
- So whoever can put a commit in main can have it. What users really trust is the GitHub account that owns this, with its tokens and the machines
  that hold them: who has one of those needs no key to give everybody a bad file.

Lost or stolen, it takes a new one, and each user is asked for each permission once more. If it was stolen, the release says so, and that each user
has to take back what they allowed, or an app signed with the old one still has it: `tccutil reset All io.github.luizomf.sofya-term`. To make one:

```sh
export SOFYA_KEY_PASSWORD=$(openssl rand -hex 32)       # keep it, and the file, where nobody else looks
tools/sign.sh new sofya.p12                             # what it says goes in tools/sign.sh
base64 -i sofya.p12 | gh secret set SOFYA_KEY --env release
printf %s "$SOFYA_KEY_PASSWORD" | gh secret set SOFYA_KEY_PASSWORD --env release
```
