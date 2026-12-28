# Names 0.26.1 (app and module): Messages says what it knows

- Opening Names no longer says in red that this wallet doesn't hold your main name while your names are
  still being read. The Messages card says "Checking…" until the chain has answered.
- "Turn on messages" is shown only once it is known that messages are off, not while checking or after a
  read that failed.
- When another app has started Basecamp's messaging on a different network, Messages says "Other network"
  and what to do, and holds what you write. Before, it said "Online" and "Sent" though nothing arrived.
- The Messages page gives its space to the conversation: what was five lines of status is one, with the rest
  behind "Details"; warnings still show by themselves. Short messages no longer wrap early.

Known limit: Names can't move the shared messaging node to its own network; Basecamp has to be restarted.
