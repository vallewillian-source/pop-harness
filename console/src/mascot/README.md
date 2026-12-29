# Mascot

The assistant mascot of the Console: one character, short clips, a director that decides which clip plays.
Everything runs in the browser, on one canvas and one clock, and stops when nothing moves.

| File | Role |
|---|---|
| `clip.ts` | What a clip is: states, topics, cues, channels, `defineClip` |
| `pose.ts` | Body and face channels, and the named faces |
| `clips/` | The clips. Base shelves load per state; `clips/more/` loads after them; `clips/more/dates.ts` only on a date |
| `props.ts`, `clips/props.ts`, `clips/shapes.ts` | Registry of the objects, the shared ones and their shapes |
| `player.ts`, `rig.ts`, `canvas.ts` | Physics between keys, the drawing tree, the painter |
| `director.ts`, `picker.ts`, `seen.ts` | When to swap, which clip to draw, what this person has already seen |
| `almanac.ts` | Dates and hours, by the clock and the language of the browser |
| `lab/` | The page to look at all of it. It never enters the production bundle |

## Creating a clip

1. Choose the file of the state in `clips/more/` and write a `defineClip`. Times are in milliseconds, distances
   in the units of the drawing: the resting body spans -103 to 104 by -80 to 80.

   ```ts
   const idleSneeze = defineClip({
       id: "idle.sneeze",
       state: "idle",
       weight: "uncommon",
       duration: 3200,
       faces: [[300, "doubt"], [1200, "effort", 120], [1500, "cheer"], [2700, "hi"]],
       move: {
           sy: [[900, 1], [1200, 1.1, "soft"], [1300, 0.84, "enter"], [1800, 1, "settle"]],
           y: hop(1300, 14),
       },
       props: [{ id: "tissue", kind: "tissue", move: { ...swell(1700, 2300), y: [[1700, 60]] } }],
   });
   ```

2. Add it to the `export default` list of the file, and its name to `clipNames` in
   `i18n/pt-BR/mascotLab.ts`.
3. If it needs an object, call `registerProp(kind, { layer, box, draw })` beside the clip. A kind has one owner:
   registering it twice throws.
4. Look at it in the lab at 160 and 40 px, in both themes, before anything else.
5. Run `npx vitest run src/mascot`. The tests cover what the eye misses: rest at both ends, seamless loops, the
   frame at every size, objects that leave.

`kit.ts` has the usual moves (`hop`, `spring`, `fall`, `thud`, `swell`, `wave`, `flight`). A key without an ease
uses `soft`; the names are in `ease.ts`.

### Fields worth knowing

- `weight`: `common`, `uncommon` or `rare`. A rare clip is a small event with an ending of its own.
- `topic`: only for `using`, the area of the Console the person is in.
- `cue`: the clip never enters the draw and plays only when its signal is active. A date or an hour comes from
  `almanac.ts`; the others (`long`, `risk`, `waiting`, `spree`) from `components/assistant/mascotSignals.ts`.
- `loop`: the range that repeats while the state lasts. The end of the clip plays when the director lets go.
- `still`: the moment shown to people who ask for reduced motion.
- An object is anchored to the `stage`, the `head` or the `face`.

### Rules of the character

- The silhouette is the logo. The tail stays on the right: the body never mirrors.
- Only the face and the body act. No arms, and nothing moves as if held by an invisible hand: every object has a
  physical reason to move.
- Up to 48 px the body keeps at least three quarters of its width; put the object above, behind, below, on it or
  in its mouth before putting it beside.
- Flat and rounded objects, no glow, no outline, few particles, no text.
- An approval or a risky change is discreet: it never pushes the person to accept.

### What the painter supports

`canvas.ts` reads the drawing tree and paints paths, circles, ellipses, rectangles, groups, transforms, opacity,
linear gradients and dashes. It has no clip path, mask, text, `use` or `pathLength`: an object that needs
one is drawn in another way.

## Tools of the server

The assistant stream reports the tools the server runs (`tool.start` and `tool.end`, in
[`docs/reference/assistant.md`](../../../docs/reference/assistant.md), section 4.2). The panel hands them to
`mascotSignals.ts`:

| Category | State | Why |
|---|---|---|
| `query`, `knowledge`, `products` | `searching` | The server is looking something up |
| `cart`, `files`, `flow`, `transfer`, `http`, `other` and any unknown one | `thinking` | No clip says it truly: the `using` clips are about the screen |

- A search stays on for `TOOL_MS` (2.6 s) counted from its start, because the object takes about 1.3 s to arrive
  and begin to work. When the previous swap was too recent the director holds the clip for up to a second, and
  the search still gets about 1.6 s.
- After its end it waits `TOOL_GAP_MS` for the next tool of the same batch. From the second search of an answer
  on it waits `TOOL_RUN_MS`, so that a chain of quick searches reads as one.
- Only the mascot waits. Text, a screen action, an error or a refusal ends the wait at once.
- The end of the answer, an error, the stop button, another conversation and a lost connection clear the tool. One
  that never ends is dropped after `TOOL_LIMIT_MS`.
- A tool that ends as `failed` or `timeout` is not an error of the answer, so the mascot does not show one.

## Frequency

`picker.ts` draws by weight, avoids the latest clips and sets aside novelties. `seen.ts` keeps in the browser what
was already seen: a few new clips per day, one new uncommon clip per day, and a rare one at least three days after
the previous. A state needs four common clips to not feel repeated.

## Cost

A still mascot asks for no frame. Slow motion paints about 30 times per second and bursts paint at the full rate;
the player decides from the speed of what is on screen. Keep pauses in the clip: a channel that always moves is a
clock that never stops.
