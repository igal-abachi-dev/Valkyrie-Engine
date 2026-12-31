Write `rules.json`: a list of rules, in the format `valk check --rules` takes, that catches all of
these and nothing else:

- a car (anything with `Velocity`) going beyond x = 50,
- a lamp brighter than 500 W,
- anything that moves faster than 20 m/s.

`valk check --scene town.valk --ticks 600 --rules @rules.json` must pass, since `town.valk` breaks
none of them. Your rules will also be run on other scenes that do break them.
