# Scheduling and previews

Open a piece of content and choose **Schedule and share** to plan changes and make preview links.

## Scheduled changes

Plan a change, such as publishing or archiving, for a time you choose. A task checks every 30
seconds, so the change happens within about a minute of that time.

- **The plan is tied to the approved version.** If someone saves a new draft afterwards, the draft
  keeps waiting beside it and isn't published by mistake.
- **Permissions are checked again when it runs.** The person who scheduled it must still have an
  active account, be allowed to edit the content, and be allowed to use that transition. If not,
  nothing changes and the reason shows on the page.
- **A publish never overwrites a newer publish.** If a newer version went live after the plan was
  made, publishing the older one fails and says why.
- **A takedown applies to whatever is live.** Archiving or unpublishing acts on the version that is
  live at that moment.

Every outcome is logged. A change that is made shows up in the history with the note
"(scheduled)".

## Preview links

Make a link that shows the newest version, drafts included, to anyone who has it, for 1 to 30 days.

- The link is shown only once, because only a hash of it is stored.
- You can stop a link at any time.
- Preview pages ask search engines to stay away, are never cached and send no referrer.
- A wrong, expired or stopped link shows the same "not found" page, so nothing leaks.

## Preview before saving

The edit form has **Preview in a new tab**. It validates and shows the page as it would look,
without saving anything.

## Headless previews

If your public site is a separate frontend, see [Headless frontends](headless.md) for preview
addresses and the scheduling API.
