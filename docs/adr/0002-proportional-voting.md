# Pick suggestions by proportional voting

Adding up closeness across a playlist lets the biggest style in it take every place. Splitting the playlist into genres first would fix that, but genre data is patchy and the groups are arbitrary. Segue treats each seed as a voter for its neighbours and picks one song at a time, dividing a seed's vote by one plus the number of picks it already supported. Styles come out in proportion to their share of the playlist without ever being named.
