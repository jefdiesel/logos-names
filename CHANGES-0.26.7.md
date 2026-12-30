# Names 0.26.7: sharper pictures in Somewhere's rooms and private conversations, and sharp room banners

- Names makes the picture you choose there up to 1280 pixels and 100 KB (before: 800 pixels and 30 KB), still without where or when it was taken.
- It draws the ones others sent within the same limits, smaller for the list of messages and whole when you open one. Pictures on public posts stay as they were.
- It makes a room's banner in Somewhere up to 1200 by 400 pixels and 60 KB. Before, Somewhere had only a small drawing of 240 by 80.
- For app builders: `prepare_picture(path, "photo")` and `photo_picture(entry, side)`, feature `photos`; `prepare_picture(path, "cover")`, feature `covers`. They answer Names and Somewhere only.
