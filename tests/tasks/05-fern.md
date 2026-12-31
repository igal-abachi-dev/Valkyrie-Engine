In `town.valk` the entity named "fern" loses health and dies.

1. Find the tick in which its health first reaches zero or less, as the engine numbers ticks.
   Write it to `answer.json`, like `{"dies_at_tick": 42}`.
2. Change the world so that the fern is still alive after 1200 ticks, without removing its
   `Poison` component. Save it as `answer.valk`.
