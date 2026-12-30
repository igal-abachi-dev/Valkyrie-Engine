# Find out what is there

Start with the counts, then narrow down.

```console
$ valk summary --scene town.valk
$ valk tool components --scene town.valk
$ valk query --scene town.valk --with Lamp --fields Name.name,Lamp.watts
$ valk get 00000000000000c1 --scene town.valk
```

- `summary` gives counts by component and by kind of entity, the area covered, the tick and the
  state hash.
- `query` takes `--with`, `--without`, `--fields` and `--where`:

```console
$ valk query --scene town.valk --where '{"field":"Transform.position[0]","compare":">","value":1}' --fields Name.name
```

Long answers come in pages: when there is a `next`, ask again with `--cursor`.

A component's units and ranges, and what each field means:

```console
$ valk tool components '{"name":"Lamp"}' --scene town.valk
```
