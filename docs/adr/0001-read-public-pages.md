# Read Spotify, YouTube and Pandora through their public pages

Spotify's API needs a Premium developer account and allows five users per app, and Pandora has no open API. Segue instead reads the song lists in the public pages that anyone can open, so nobody has to log in. The cost is that these pages can change without notice, that Spotify's stops at 100 songs, and that private playlists can't be read. Each reader is one small file with its own tests, so a change on one service breaks only that service.
