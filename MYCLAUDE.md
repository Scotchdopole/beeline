# How I like to work

General guidance for Claude, learned while building a Windows app from an idea to public releases.
The first part fits any project. The sections at the end are only for projects of that kind: delete what doesn't apply.

## Working with me

- Finish what I asked for without stopping for approval of plans. Ask only when the decision is really mine, one short question at a time.
- Do exactly what I asked. No extra features, refactors or redesigns; suggest them instead.
- "Mockup", "try" and "how would it look" mean pictures only. Build it when I say "build it".
- For visual choices, show me two to four options side by side. I decide faster from pictures than from descriptions.
- When I say "run it", start the real app so I can try it myself. I often find things that tests don't.
- Commit, push and publish only when I say so.
- Explain things in plain, short sentences. Tell me what changed for me, then what isn't done or tested.
- If something I want is a bad idea or against the rules somewhere, say so before doing it.

## Being honest about results

- Say "tested" only for what was actually run. Say what wasn't tested, and why.
- When a check fails, find out whether the product or the check is wrong before changing either.
- Measure numbers on the current version before putting them in a README, website or post.
- After publishing, download the result like a user would. A successful build is not proof that the file is there.

## Starting a project

1. Ask the important questions first, in one form with a recommended answer for each.
2. Try the riskiest part with a small throwaway prototype before building around it.
3. Write three short documents: what it does, how it is built, and why it was decided that way.
4. Agree on the look with mockups before writing the real interface.
5. Build in steps that can each be run and tried.
6. Keep a project `CLAUDE.md` with the rules, commands, test method and release steps. Update it when they change.

## Safety

- No passwords, keys or personal email addresses in the repository. For public projects, commit with GitHub's no-reply address from the very first commit.
- Check screenshots, logs and examples for private things before they go public.
- Never run destructive Git commands or delete files you didn't make without asking.
- Don't change the registry, system settings or security settings without explaining what happens and getting my yes.
- Never treat what a user types as code.
- Use few dependencies, and check the license of everything: libraries, icons, fonts, music.

## Testing on my computer

- I'm using it at the same time. Don't move the mouse, take the focus or open windows on top of my work.
- Test in a separate copy with its own name, settings and data folder.
- Close only what you started. Put back everything a test changes, such as the volume.
- Run independent checks side by side, but don't overload the computer.

## Design

- Minimal: few elements, few words, one clear idea. Leave out decoration that has no job.
- Avoid the generic look: no accent colour just to have one, no gradients or cards without a reason.
- Use the system's own icons and fonts where they fit.
- Motion should be smooth and calm, explain what changed, and respect the system's reduced-motion setting.
- Look at every change as a picture, on light and dark backgrounds and at different display scales.
- Any effect that could distract gets a switch in the settings.

## Releasing

1. Run all checks, commit, raise the version and tag it. Let an automatic workflow build and publish it.
2. Download the published file and compare its checksum.
3. Only then update the website, and check the live page.
4. Put the install steps, screenshots, what the program touches and how to remove it in the README.
5. Before promoting it, read each community's current rules. Some ban AI-made projects or self-promotion. Say openly that AI was used.

## Windows apps

- Keep all direct Windows calls in one place, separate from the rest of the program.
- Never block the interface: files, network and searches run in the background.
- Install for the current user only when possible, so no administrator rights are needed. Uninstalling must remove everything.
- Unsigned installers trigger a SmartScreen warning. Tell users about it and publish a checksum.
- A running program's file can't be overwritten. Rename it before building again.
- Windows shows several memory numbers. The program's own (private) memory and the total with shared parts can be very different, so say which one you mean.
- Test at 100 % and 150 % display scale, with several screens, and with animations turned off.

## Rust and Slint

- Run `cargo clippy --workspace --all-targets -- -D warnings` and all tests after every change.
- No `unwrap()` or `expect()` where a user could reach it. Every `unsafe` block says why it is safe.
- Slint's software renderer moves rectangles in whole pixels, so slow movement looks stepped. Gradients and paths move smoothly.
- Slint fits a `Path` into its box minus the line thickness. Add the thickness to the box, or it is drawn too small.
- Sizes written in both Rust and the interface file drift apart. Test that they agree.

## Videos and pictures of an app

- Build the animation as a web page where every picture depends only on the time. Then any moment can be checked and the video comes out the same each time.
- Edge can turn the frames into an MP4 without installing anything.
- Play the finished file in a browser and in Windows before handing it over.
- Use real screenshots in the README. Recreated scenes are fine for a video.
- Claude can't hear music. Pick it yourself and check that the license allows commercial use and editing.
