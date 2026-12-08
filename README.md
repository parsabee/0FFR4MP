# Offramp

An endless freeway runner on [Stick Shift Engine](https://github.com/parsabee/StickShiftEngine).

<h2 align="center"><a href="https://parsabee.github.io/0FFR4MP/">▶ Play Here</a></h2>

<div align="center">

[![CI](https://github.com/parsabee/0FFR4MP/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/parsabee/0FFR4MP/actions/workflows/ci.yml)
[![Play](https://img.shields.io/badge/play-in%20your%20browser-0B6B3A)](https://parsabee.github.io/0FFR4MP/)
[![Engine](https://img.shields.io/badge/engine-Stick%20Shift%20Engine-B7410E)](https://github.com/parsabee/StickShiftEngine)
<br>
[![License](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.91%2B-orange?logo=rust)](rust-toolchain.toml)
[![Platforms](https://img.shields.io/badge/platforms-macOS%20%7C%20web-lightgrey)](#run-it)
[![Graphics](https://img.shields.io/badge/graphics-Metal%20%7C%20WebGPU-8A2BE2)](docs/ARCHITECTURE.md)
[![WebAssembly](https://img.shields.io/badge/WebAssembly-wasm32-654FF0?logo=webassembly&logoColor=white)](#in-a-web-browser)

</div>

<p align="center">
  <img src="docs/images/traffic.gif" width="49%" alt="Weaving through the city's traffic at twice the speed, into a curve">
  <img src="docs/images/rival.gif" width="49%" alt="The rival, black with a yellow stripe, comes past and cuts in to brake-check">
</p>
<p align="center">
  <img src="docs/images/chase.gif" width="49%" alt="A police chase at night in the rain, the cop's roof bar flashing">
  <img src="docs/images/crash.gif" width="49%" alt="A crash at top speed: the car thrown up in flames">
</p>

You drive a car forward down a three-lane elevated freeway through a city: downtown
towers, blocks of shops and flats, suburbs and factories, in Pacific Northwest woods. The road
curves left and right, gently at first and sharper the longer you drive. The traffic drives too, slower than you, so you keep catching up
with it; steer around it. The road, the traffic, the roadside buildings, the
guardrails, the streetlights and the terrain are all **streamed** as you go, so the
run is endless, and the score climbs faster as the run speeds up, until you hit something.
The day moves as you drive, from afternoon through dusk and night to dawn and back.

The game uses nothing but the engine's public API; the engine comes from its repository's
`main` branch, its exact commit pinned in `Cargo.lock` ([`Cargo.toml`](Cargo.toml) says how
to move it). [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
walks through how the game is built: the `Game`/`EngineCtx` boundary, the fixed-timestep loop,
streaming and the floating-origin rebase, asset loading, the render seam, the time of day and
the night lights, and the HUD.

## Run it

```sh
cargo run -p offramp                        # windowed, Metal backend (macOS)
cargo run -p offramp -- --smoke             # headless oracle: 120 frames, exits 0
cargo run -p offramp -- --time-of-day night # hold one time of day instead of cycling
cargo run -p offramp -- --weather rain      # begin every run in the rain (or cloudy, or clear)
cargo run -p offramp -- --level 1           # begin on the two-way road on the ground
cargo run -p offramp -- --level 1 --one-way # begin on a one-way road on the ground
cargo run -p offramp -- --two-way           # begin on a two-way freeway
cargo run -p offramp -- --ramp 2-left-oneway # begin just short of an exit: the freeway's left one
cargo run -p offramp -- --speed 3           # begin each run faster: 1 (the usual) to 5 (top speed)
cargo run -p offramp -- --descent           # begin just short of where the freeway comes down
cargo run -p offramp -- --ascent            # begin just short of where a road on the ground rises
cargo run -p offramp -- --seed 42           # drive the road seed 42 lays (each launch prints its own)
cargo run -p offramp -- --cops 2 --cop-every 20  # up to 2 cops at once, one every 20 s or so (--cops 0: none)
cargo run -p offramp -- --chase             # begin every run with a cop on your tail
cargo run -p offramp -- --road-rage         # begin every run with the rival on your tail
cargo run -p offramp -- --extra-life        # begin every run holding a spare life
cargo run -p offramp -- --ambulance-every 30 # an ambulance every 30 s instead of 5 minutes
cargo run -p offramp -- --rival-every 30    # the rival every 30 s or so (default 120)
cargo run -p offramp -- --best 60000        # preview the showroom as if 60,000 were your best (saves nothing)
cargo run -p offramp -- --unlock blue,rival  # those paints unlocked in CARS, whatever your best (or --unlock all)
cargo run -p offramp -- --unlock-at blue=500,rival=2k  # the scores that unlock them, for this launch
cargo run -p offramp -- --record            # record the run to recordings/offramp-<time>.mp4 (720p)
cargo run -p offramp -- --diagnostics       # capture diagnostics from launch (or Graphics ▸ ⌃⌘D any time)
cargo run -p offramp -- --device iphone-15-pro  # in an iPhone 15 Pro's window (--landscape on its side)
```

The windowed path opens a Metal window. The `--smoke` path boots the same game under
the engine's headless driver against a `NullRenderer`, simulates 120 frames with **no
GPU and no Metal device**, prints `smoke: 120 frames OK`, and exits 0 — so it runs on
headless CI runners. Headless input is empty after the opening start tap, so the car
runs straight down the middle lane: a fully deterministic run.

### In a web browser

Offramp also runs in a web page, as WebAssembly on WebGPU, through Stick Shift Engine's
browser host (`stickshift-web`). It needs a browser with WebGPU: a recent Chrome, Edge or
Safari.

```sh
rustup target add wasm32-unknown-unknown       # once
cargo install wasm-bindgen-cli --version 0.2.128 --locked  # once: Cargo.lock's wasm-bindgen
./scripts/web.sh serve                         # build into target/web, serve it at localhost:8000
```

`scripts/web.sh` builds the game for `wasm32-unknown-unknown`, runs `wasm-bindgen` for its
JavaScript glue, and puts it in `target/web` with the page ([`web/index.html`](web/index.html))
and the files the game loads. Any static web server can serve that folder.

**On GitHub Pages.** [`.github/workflows/pages.yml`](.github/workflows/pages.yml) runs
`scripts/web.sh` on every push to `main` and publishes `target/web` as the repository's Pages
site, `https://<owner>.github.io/<repo>/`. GitHub serves Pages from a private repository only
on a paid plan, so the workflow skips while the repository is private; once it is public, turn
Pages on with **GitHub Actions** as its source (Settings ▸ Pages), and the next push to `main`
(or running the workflow by hand) publishes it.

The page fetches every file the game loads before it starts (a page has no filesystem),
counting them in on a green sign, then opens on the title as the window does. The keys go
to the game from the start; the sound starts at your first key, click or tap, the earliest a
page may play it (on an iPhone, even with the ring switch on silent). On a phone the page
fills the screen above the browser's toolbars, and it plays by touch: a tap on the menus,
and on the road a steering wheel and two pedals at the foot of the screen (see [Controls](#controls)). Your four best scores and the paint you drive are kept in the page's `localStorage`.
The address carries the flags the command line does: `?road-rage&seed=42&unlock=blue,rival`
runs as `--road-rage --seed 42 --unlock blue,rival` would (the window's own, `--record`,
`--device` and `--diagnostics`, do nothing there). One is the page's own: `?perf` shows, at
the top of the page, the frame rate, the frame times and the main thread's share of them, the
size the canvas draws at, and what each frame drew. A phone's 3× display draws at 2×, which
the browser scales up the rest of the way: every pixel costs a phone's GPU, and an iPhone 13
couldn't keep up with them all.

The main menu has no QUIT, since the page is the game; QUIT on the pause menu and the
game-over screen still goes back to the main menu. The page's SETTINGS have a FULL SCREEN
toggle as well as the FPS count's (the F key toggles full screen too). Leaving full screen
mid-run pauses the run, since the browser takes Escape, the pause key, to leave it. An
iPhone's Safari has no full screen for a page, so there the toggle isn't shown. Everything draws as it does in the window,
the smoke, sparks, flames, tyre smoke and rain included: the engine's WebGPU renderer spawns,
moves and draws the particles on the GPU as its Metal one does.

### In an iPhone's or iPad mini's window

`--device <DEVICE>` runs the game in a window the size and shape of a device's screen, in its
points: every iPhone from the iPhone 13 on and every iPad mini from 2021 on (`--list-devices` lists
them, with their points, pixels and safe areas), upright, or on its side with `--landscape`. The HUD
gets the device's safe area, so it keeps clear of the notch or Dynamic Island, the home indicator
and an iPad's status bar as it would on the device, and the device's tuning (below). The window
shrinks to fit a small screen, keeping the device's shape, and its pixels are the Mac's. The screens
come from the engine (`stickshift_core::IPHONES`, `IPADS`, `RunConfig::device`). With `--record`,
the movie is the device's shape.

### The HUD on any screen

The HUD's position and size both follow the window. Everything is laid out in the safe area (the
title centred, the score plate in its top-left corner, the key hints at its foot), and sized from
the window's shorter side: the square root of that over the 600 points of the window it was laid
out for, between 0.7 and 1.6 (so about 0.8 on a phone, 1 in the default window, 1.35 on a full
screen), so text stays readable on a phone and is not huge on a big screen. Then each part fits on
its own: a title sign too wide for a phone shrinks to the screen's width without taking the prompt
and the hints down with it, and on a screen too short for the title to sit centred over the hints,
it rises above them, and everything shrinks together if even that does not fit. The game-over
board and its prompt fit the same way. A test checks every device, upright and on its side, on the
title, while driving and on game over: everything inside its safe area, nothing overlapping.

While driving, the signs along the top (the score plate, the spare life's sign, the "×2" and the
POLICE PURSUIT or ROAD RAGE sign) keep off the road ahead, so you can always see it out to the
horizon, and they never move. Every screen gets the one layout the narrowest phone needs, scaled up
with the screen: the score plate in the top-left corner of the safe area (clear of the notch or
Dynamic Island) with the spare life's sign and the "×2" in a row under it, and the alert sign in the
top-right. It is worked out once for each screen size, against where the road runs with the camera
at rest down a straight road, whichever lane you are in, and only where the signs at their size
would reach the road are they made smaller (on a phone held upright, a little). They make room for
every sign whether it is up or not, and for a six-digit score, so nothing jumps while you drive:
not when a sign comes or goes, nor as the camera lags you speeding up or swings through a curve,
nor in a crash. Resize the window and they settle once for the new size. A test checks every device
and windows from a narrow strip to an ultra-wide one, at either scale, for overlaps and for the road
ahead under any sign, and another drives a phone through curves, braking, boosts and crashes to
check they never move.

On top of that, `HUD_DEVICE_TUNING` in [`config.rs`](src/config.rs) tunes it for particular devices
by their `--device` name: each part's size (`title`, `hints`, `score`, `board`, and all of it,
`scale`) times a factor. The 13 mini (the narrowest) and the Duo, closed and open, have a start.

### Recording a run

`--record` records the window, HUD and all, to an H.264 movie for diagnosis: to the file named
(`--record run.mp4`), or without one to `recordings/offramp-<time>.mp4` (kept out of git).
`--record-res 480p` makes it 480 high instead of the default 720; it is as wide as the window's
shape makes it. The movie is finished when the window closes, and the game prints where it went,
its size, and how many frames it holds (and dropped). Frames are captured on the GPU and encoded by
the system (AVFoundation), so recording never stalls the game: a frame the encoder is not ready for
is dropped, and the movie still plays at the game's pace. No sound is recorded. The seed is printed
too, as always, so `--seed` drives the same road again.

### Capturing diagnostics

When something looks wrong, the **Graphics** menu's *Start Diagnostics Capture* (⌃⌘D) starts a
capture, and *Mark Moment* (⌃⌘M) marks the instant you see it; ⌃⌘D again stops it. `--diagnostics`
starts one at launch. Each capture is a folder of its own, `diagnostics/offramp-<time>/` (kept out
of git), printed when it starts and stops:

- `footage.mp4`: the window, HUD and all, 720 pixels high.
- `frames.csv`: a row for every frame, timed to the footage. First the engine's figures: frame,
  CPU, GPU, physics and render times, draws, lights (and any left out of the light budget), live
  meshes and textures, GPU and process memory, entities, the camera's place and distance from the
  origin, the rebases. Then the game's: the run's state, distance and speed, the car's place in the
  world and its true place on the road, its level, the score, the chases, the time of day.
- `events.csv`: hitches, rebases, marked moments, settings changes, resizes.
- `session.json`: the machine, the settings, the seed and flags, and a summary (frame-time
  percentiles, the worst frames, peak memory, the furthest from the origin, the marks).

### Where the assets come from

The demo loads its models, textures, sounds and font from an `assets/` directory that it finds
**once, at startup** ([`asset_root.rs`](src/asset_root.rs)). The first of these that holds the
assets (has a `road.gltf`) wins:

1. `$OFFRAMP_ASSETS`, if set (point it at any directory holding the files below). When it is
   set it is the only candidate: if it holds no assets the binary says so and exits 1, rather
   than quietly using another directory;
2. `<exe dir>/../share/offramp/assets`: an installed layout, where `bin/offramp` sits beside
   `share/`. Symlinks to the binary are resolved first, so a linked binary finds its own
   `share/`;
3. `<exe dir>/assets`: a flat layout, assets beside the binary;
4. this crate's [`assets/`](assets) at build time, which is what `cargo run` and `cargo test` use.

If none exists the binary prints every path it tried and exits 1. To see which one was chosen:

```sh
cargo run -p offramp -- --print-assets-dir
OFFRAMP_ASSETS=/path/to/assets cargo run -p offramp -- --smoke
```

Only the files the demo loads ship in an installed `assets/` (the models, `road.gltf` and `road_wear.gltf`, the
sounds, `font.bin` and its licence `font-OFL.txt`, and the engine's logo, `engine_logo.gltf`, its
image inside it); the baker sources (`asphalt_src.jpg`, `font.ttf`) stay in the source tree. Every
asset the game loads is loaded from its file's bytes ([`src/files.rs`](src/files.rs)), so each
`.gltf` carries its buffers and images inside it: a web page has no folder to look beside it in.

### Controls

| Key | Action |
| --- | --- |
| `Left` | Steer left, for as long as it is held; in the driver's handbook, the page before |
| `Right` | Steer right, for as long as it is held; in the driver's handbook, the next page |
| `Up` | Accelerate, for as long as it is held; in a menu, the button above (on a wheel, the item above) |
| `Down` | Brake, for up to 0.3 s: any longer and the camera runs into the car; in a menu, the button below (on a wheel, the item below) |
| `Space` | Press what is in a wheel's band (on the main menu, DRIVE starts the run; after a crash, RESTART replays) |
| `Escape` | Pause the run, and resume it; in the showroom or the driver's handbook, go back to the main menu |
| Mouse | Click a menu's button, or the pause button (top right); drag a wheel round, or tap an item on it; swipe the driver's handbook's page across to turn it; in the showroom or the handbook, the U-turn sign (top right) |
| Touch | A tap does what a click does, and a swipe what a drag does. On the road, the touch controls stand at the foot of the screen, under the car: a steering wheel in the bottom-right corner, and the brake and gas pedals in the bottom-left (the brake the wider, on the left, as in a car). Drag across the wheel to turn it, right to steer right; a little turn steers a little, and let go it comes back and the car lines up with the road. Hold a pedal to brake or accelerate; they are never down together (with a finger on each, the brake wins). Each finger is its own, so one thumb steers while the other works the pedals; the mouse, held down on them, does the same. The wheel turns and the pedals go down with the arrow keys as well |
| `Cmd-Q` | Quit (as does the window's close button) |

The car drives forward by itself, speeding up as the run goes on, and the arrow keys
**steer** it: the front wheels turn while a key is held, and the car goes where they
point. Let go and it lines up with the road on its own, wherever it is on it: on a
straight it straightens up, and in a curve it follows the curve round. The
faster you go, the less the wheels can turn, so a lane change takes about the same half
second at any speed. Steer hard, holding a key at full lock for a moment or flicking from
one lock to the other, and the rear tyres lay dark marks on the road that fade over a few
seconds; a quick lane change leaves none. Hold `Up` to **accelerate**: the car speeds up
to twice the run's speed over a second held and stays there, and eases back over half a
second once you let go. As the power comes on the car squats back on its rear wheels, its
nose kicking up and settling level once it is up to speed, and the rear tyres puff smoke
that thins as the speed builds; ease off and the nose dips. Going faster scores faster,
but it makes every hit harder (below), the traffic does not speed up with you, and a bump
knocks the accelerating out. Hold `Down` to **brake**: the car slows, its brake lights
glowing red (and at night lighting the road behind it), its nose diving onto its front
wheels, its tyres screeching and laying dark marks, and it drops back toward the camera;
let go and it picks up again over a second. But the camera does not brake. Hold `Down` any
longer than 0.3 s (by when the car is down to 70% of its speed) and the camera runs into
the back of the car: the lens cracks, with the car still there behind the glass, and the run
is over. Brake again before the car is back up to speed and the brakes are still part way
on, so there is even less than 0.3 s before the camera hits. Braking beats accelerating when both are held, the traffic ahead
keeps its speed (so braking opens a gap to it), and nothing behind ever catches you up.
Hit another car or a guardrail hard enough and the run ends in a
crash; anything softer is a bump, and the run goes on (below). `Space` does nothing
mid-run: it starts the run, skips the rest of a crash, and on the game-over screen
presses RESTART (or QUIT).

### Scoring

The score counts the run's speed in points a second: 14 a second at the start, climbing as
the run speeds up to 45 a second at its fastest. Hold `Up` and it counts **double** for as
long as you hold it, exactly ×2 however fast the car is going; a white ×2 sign stands
beside the score while it does. A bump costs speed, so it costs score too.

**Near misses** pay a bonus: thread between two cars side by side (driving down the line
between their lanes), or between a car and a guardrail, with half a unit or less to spare
on each side, and you get **+100**, shown on a white sign that rises over your car, a needle
and its red thread pictured on it: threading the needle. The
bonus grows as the run speeds up (about +320 at top speed) and doubles with the ×2. Each
pair of obstacles pays once, and a pass that touches either is a bump, not a near miss.

**Cops** pay on signs of their own (below), each grown with the run's speed and doubled
with the ×2 like a near miss: **+1000** for losing them (at least +2000, since holding `Up`
is how you lose them) and **+200** for slipping past one unseen, on a yellow sign
picturing a police car and an arrow sweeping past it; and **+200** for each one you make
crash, on a yellow sign picturing a police car in a crash's burst. Making **the rival**
crash pays **+300**, the same way, on a black sign lettered in yellow, its car (yellow,
its stripe black) in a burst.

### Crashes

How hard a hit is depends on how fast you are going and what you hit. Driving square
into the back of a car counts your whole speed, so it ends the run from the very start.
A glancing hit on a car (side to side, or a clipped corner) counts for less, and a
guardrail for less still. So early on, when the run is slow, a glancing hit or a scrape
along a rail is only a bump: the cars knock apart in a spray of sparks, each turned away from the other, and
the run loses a little of its speed (never dropping below where it started). As the
run speeds up the same hits become crashes: glancing hits on cars from about 20 seconds
in, the guardrails from about 47, and from then on every hit.

A crash plays out. The cars in it carry on as they were moving and meet as solid
bodies with mass: a car you hit square on gets shoved ahead, one you clip off its
centre spins away (and so do you). And the faster you were going, the harder it goes:
past the bare minimum for a crash, the impact throws the cars apart faster than they
met and up off the road, flipping a car hit in the back end over end and rolling one
hit in the side. They come down, bounce, and slide and skid to a stop on their wheels,
sides or roofs; they bounce off the guardrails, and any car the wreck runs into joins
it; the rest of the traffic brakes for it. The camera stops following at the impact,
drifting to a halt while it watches. A beat after everything has come to rest (four
seconds at most) the GAME OVER screen comes up; `Space` skips straight to it.

Sparks fly wherever metal meets metal or the road: from the point of every hit, more the
harder it is, from a car grinding along a guardrail, and from one sliding on its side or
roof. They streak off with the speed of the car they came off, slow in the air, and bounce
along the road as they cool from yellow to a fading orange. They are the engine's GPU
particles.

The wreck shows how hard the crash was, from under its bonnet, for as long as it stands.
A crash only just hard enough to be one leaves the car steaming. A harder one pours black
smoke: a square hit from about 20 seconds in, or from the start with the boost on. The
hardest set it burning under its smoke: a square hit from about 45 seconds in, or a few
seconds in with the boost on. Glancing hits and rails count for less, so they need more
speed for each.

### Spare lives

A spare life saves a run from its crash. The crash plays out as ever, and then the car
is back on the road where it came to rest, in the nearest open lane, straight down the
road at the run's speed, its score and distance its own still. For three seconds it
flickers and the traffic passes straight through it (no bump, and no near miss paid for
it either), so it is not caught again in the wreck it came out of or by the next car
along; the guardrails still hold it. The cars its crash caught play their crash out
behind it, and any chase is over. Skipping the crash with the start key revives it at
once. A crash with no spare life left ends the run.

While you hold one, a round blue sign with a white cross, a motorist-services sign for a
hospital, stands under the score on the left, the "×2" sign under it on the right while the score counts
double: two squares, the score's plate and the two of them a square together. It goes once
the life is spent; the "×2" keeps its own place.

**Ambulances** carry them. Every five minutes of driving, whatever else is on the road
(chases and all, and counting across runs), an ambulance comes as the next car in the
traffic, its red and white roof lamps flashing. It keeps to the road: it never takes an
exit, moving out of an exit's lane before the ramp leaves. Pass it as close as a car would honk at (it
doesn't honk) and it hands you its spare life: the round blue cross sign rises over your car, and
the one beside the score comes up. You can carry only one, so holding one already, nothing
happens; and each ambulance has only one to give. `--ambulance-every <SECONDS>` sets how
often they come, and `--extra-life` begins every run holding a spare life.

### Curves

The road runs in straights and curves, each curve turning left or right by an angle of
its own. A curve eases in and out, its bend building and fading the way real freeway
curves are laid out, so the steering it asks for does too. A session starts with long
straights and gentle curves of about 10°, and over its first ten minutes of driving the
curves come more often and turn further, up to about 60°. That clock runs on driving
time across the whole session, through crashes and replays, like the time of day.
Every curve is wide enough to take flat out at top speed, with grip to spare for
dodging traffic in it: the car has no brake, so there is never a curve you cannot make.
The road wanders but keeps going forward: it never points more than 60° off its
original heading.

### Traffic

There are six kinds of car on the road: a hatchback, a saloon, an SUV, a coupé, a taxi
and a police car, which is always a cop (below). The first four come in five colours each, the model's own and four more
(no yellow or orange, so the taxi and your car stand out), and every car gets one at
random. Their paint and glass have a clear coat that mirrors the sky, so even a black car
keeps its shape in a building's shadow. Your car's body has it too, in every paint.

**Buses and trucks** come too, about one vehicle in seven: a city bus, a school bus, a box
truck, a truck towing a box trailer, and a semi. They are slower than the rest of the traffic
(30–38% of your speed, where the cars are 40–80%), so the cars behind pull out round them, and
they keep to the right: each comes in the rightmost lane it may join, in the middle of it,
and keeps to it. They never take an exit: where the right lane becomes an exit's, a bus or
truck moves over into the lane beside it and back once the ramp has gone. On a two-way road
they come the other way too, on their own right.

Every traffic car cruises at its own speed, somewhere between 40% and 80% of yours, so
it speeds up as your run does but you always gain on it. It keeps its distance from the
car ahead, braking when it closes in, and its brake lights come on when it does. A car
stuck behind a slower one moves over to pass it when the next lane has a safe gap, and
now and then a car changes lanes for no reason at all. Three drivers in four put their
blinker on a second before they move; the rest just go.

Drivers don't all keep to the middle of their lane. Each keeps a place of its own across
it, anywhere from hugging one edge to hugging the other, and keeps it in every lane it
moves to; in the outer lanes that runs right out to the yellow edge line, but never
over it. So there's nowhere across the road, against a rail or astride a lane line,
that traffic never drives through.

Traffic never drives into you. A car won't move into a lane you're coming up on, or
across you when you're driving beside it in its own lane, and it goes back if you close
in while it's moving over. Cars in one lane follow each other rather than squeeze past
side by side. If you touch a car, it's because you drove into it.

### The title

A session opens on black. Stick Shift Engine's logo fades up and away, then the game's
own sign fades up: a green guide sign reading OFF-RAMP with an exit arrow. Then the
black lifts on the freeway seen from a drone hovering beside it, swaying a little,
looking back down the road through a long lens at the traffic coming up it. The main
menu comes up at the foot of the screen as a wheel: DRIVE, HANDBOOK, CARS, SETTINGS
and QUIT round a drum, the one picked in a band outlined in white, the ones either side
of it above and below, smaller and fainter, white lettering on nothing (a soft shadow
under it reads over the scene). The wheel goes round: on past QUIT is DRIVE again.
Only the OFF-RAMP sign (and, paused, the PAUSED sign; in the settings, the SETTINGS
sign; in the showroom, the CARS sign) is on green. Nothing skips any of it: the menu takes its keys once it is up, about
six seconds in. `Up` and `Down` turn the wheel an item at a time (DRIVE is in the band to
begin with), easing round; the mouse drags it round, pulled up or down, and lets it
settle on the nearest; a tap on the item above or below turns that one into the band; and
`Space`, or a tap on the band, presses what is in it. HANDBOOK goes to [the
driver's handbook](#the-drivers-handbook); CARS goes to [the showroom](#cars); SETTINGS
opens the settings; QUIT closes the game.

SETTINGS fades the OFF-RAMP sign and the main menu over to a green SETTINGS sign in the
middle of the screen, over a list of toggles, each reading its setting and whether it is on:
FPS COUNT (and, in a web page, FULL SCREEN, first), then BACK. `Space` or a tap on the band
turns the one in it on or off; BACK, or `Escape`, fades back to the main menu. With FPS COUNT
on, the frame rate stands small at the top of the screen, in its middle, over everything,
from the title through every run: "60 FPS", read every half second. It is kept in the save,
so it stays on from one launch to the next.

Your car waits out of sight, far back down the road, and its lane stays open: the
traffic keeps to its lanes on the title, and keeps coming however long you watch. Press
DRIVE and the car comes up that lane out of the haze, fast. It goes past the drone,
braking down to the run's speed, while the drone swings round behind it and its lens
widens: it becomes the chase camera. One second after the key the car is yours, and the
score fades up. (How it all sounds is [below](#the-hud).) A replay after a crash starts straight away, as it always has.

### Cars

CARS on the main menu goes to the showroom of the cars to drive. The camera looks
up from the drone's view into the sky and rises into it, and the freeway's sound fades
away under it. Up there, out of its sight, the world moves on to a level stretch of
three-lane road further along, picked at random each time (each lane its own, no
interchange near), with no traffic on it at all. The camera comes down to the road there
still looking up, the buildings rising round it, and looks down at your car: in the
middle lane, floating a hair over the road, turning slowly, the camera in front of it
looking back down the road. About two and a half seconds from the key to the car. As the
camera comes down, the showroom's music comes in: the driving theme, its melody and its
chords, played as arcade smooth jazz (a square-wave lead softened into a soprano sax, an FM
electric piano, a sliding bass, a soft drum machine, vibraphone fills). Under it, softly,
your car's engine idles. Both fade away as the camera rises on the way back.

In the top-left corner, where the score stands while driving, a green CARS sign, and
at the foot, where the main menu's wheel stands, a wheel of your car's paints, turned as the
main menu's is: each a ribbon in its bodywork's colour with one stripe along it in its
stripes'. Turning it shows your car in each paint; `Space`, or a tap on the band, picks
the paint in it and goes back to the main menu, and from then on you drive it. Going back
with the U-turn sign or `Escape` picks nothing: you drive what you drove before. A locked
paint can't be picked. Your car starts in its own, yellow with a black stripe, and white
with a black stripe is yours from the start too; your best score of any run unlocks the
rest:

| Paint | Unlocked by a best of | Its hint |
| --- | --- | --- |
| Yellow, a black stripe | (to begin with) | |
| White, a black stripe | (to begin with) | |
| Blue, a white stripe | 15,000 | 15K |
| Red, a white stripe | 20,000 | 20K |
| Green, a white stripe | 30,000 | 30K |
| `...` | 50,000 | |

The run that unlocks a paint says so as it ends: under the game-over board, a blue NEW
COLOR UNLOCKED banner with the ribbon of each paint it unlocked (NEW COLORS, for more than
one). Pick it in CARS to drive it.

A paint not unlocked yet stands in the car's place blacked out, a flat black silhouette
turning on the road, and the word hinting how to unlock it on a yellow sign under the
CARS sign, where the spare life's sign stands while driving; the car you drive stays
as it was. The last is hidden: no ribbon but `...` on the wheel, and no hint, until it is
unlocked. It is the rival's, black with a yellow stripe; drive it, and the rival comes
yellow with black stripes, your car's own way out. Your four best scores (the
game-over board's scoreboard) and the paint you drive are kept from one launch to the
next, in `~/Library/Application Support/Offramp/save.txt` (`--best SCORE` previews the
paints as if SCORE were your best, and keeps nothing). In the top-right corner, where the pause button stands while driving, a
white U-turn sign: click it, or press `Escape`, and the same move plays the other way, up
into the sky and down to the main menu on a freeway further on with its traffic and its
sound back, CARS still highlighted.

For trying them out, `--unlock PAINTS` has paints unlocked whatever your best (`blue`,
`red`, `green`, `rival`, comma separated, or `all`), and `--unlock-at PAINT=SCORE,...`
sets the best score that unlocks each, in place of its own (`500`, `2.5k`, `1m`; the hint
follows it). Both last for the launch: your best and the paint you pick are still saved,
but a paint given by `--unlock` is yours to drive only while it is given.

### The driver's handbook

HANDBOOK on the main menu goes where CARS does, the same way: up into the
sky, down to a level road of its own with no traffic on it, and the showroom's jazz coming
in; but no car stands on the road there, and no engine idles under the music. In the top-left
corner a green HANDBOOK sign stands where the score does while driving, and
under it a page of the game's rules, set as a state's driver handbook is: on paper, its
section's number and title in a green band across its top, then its rules, each numbered
(1.1, 1.2...), headed in green capitals, a few plain sentences, and beside most the road
sign the game shows for it; at its foot, the handbook's name and the page's number. Its
type is as big as the page has room for.

| Page | Section | Its rules |
| --- | --- | --- |
| 1 | Controlling your vehicle | steering, accelerating, braking, stopping |
| 2 | Rules of the road | scoring, near misses, collisions, exits, wet roads |
| 3 | Other road users | police, losing the police, the rival, spare lives |

One page shows at a time, a dot for each under it. Swipe it across (drag it with the mouse)
and the next page comes in from beside it, `Left` and `Right` turn a page, and it stops at
the first and the last. The U-turn sign, or `Escape`, goes back to the main menu.

### Pausing

`Escape`, or a click on the pause button, pauses the run. The world stands still under a
dim, and a green PAUSED sign comes up over a wheel of RESUME (in its band) and QUIT, worked
like the main menu's but stopping at either end rather than going round. The car goes quiet (its engine, the brakes, a chasing cop's
siren); the music and the freeway play on. RESUME, or `Escape` again, picks the run up
where it was. QUIT ends it, its score not kept, and the main menu comes back up on the
drone's view of the road further on, its sign up on black as the black lifts (no logos
this time), the music stopped and the freeway's sound back up on its own.

### The HUD

The HUD is freeway signage, in Overpass (the open-source descendant of the US
freeway-sign lettering). While you drive,
the score sits on a small green plate in the top-left corner, like a mile marker, with
two squares under it for a spare life and the "×2": the three a square. The top-right
corner is its mirror: two squares on top (the pause button, a stop sign, a red octagon
reading STOP, in the corner, and beside it while it rains, a yellow slippery road sign, a car
skidding on a warning diamond) over a plaque as wide as the two. While a cop chases you, a yellow POLICE PURSUIT plaque rises into that place, two
beacons on its top edge flashing red and blue with the cop's roof bar, and it fades away
once you have lost them. While the rival chases you, a ROAD RAGE
plaque stands there instead: the same plaque turned inside out, black with a yellow
border and yellow lettering, like the rival's car. After a crash, a yellow GAME OVER plaque
hangs over a green board listing the run's score and, under a white rule, the scoreboard:
your four best scores of any run, 1ST to 4TH, kept from one launch to the next, with a bar
in each row still empty. The run's own row is lit yellow when it makes the scoreboard (it
must beat a score to take its place), and a yellow NEW BEST strip runs along the board's
foot when it beat your best, a blue NEW COLOR UNLOCKED banner under it when the
run unlocked a paint for your car ([Cars](#cars)), and under them a wheel of RESTART (in its band) and
QUIT, worked like the pause menu's: RESTART begins another run, QUIT goes back to the main
menu. At night the green signs' borders and lettering
glow, as real signs do in headlights.
Progress and the crash report are also printed to stdout.

Sound: the title opens on silence, and the freeway's traffic comes up out of it by the time
the engine's logo is gone, on its own, not loud but plainly heard. Press `Space` and your
car's engine comes in from far off, louder and higher and louder, a whoosh as the car goes by
the drone, while the traffic sinks under it. As the car becomes yours the crescendo drops away
and the music cuts in. It loops for the rest of the session, across crashes and replays alike,
over a soft bed of freeway traffic. Under them the car's engine hums, and roars while `Up` is held, its tyres
chirping as you press it; the tyres skid as they start to leave marks, a car you pass
close enough to count as a near miss honks at you, and a bump thuds. A cop chasing you
wails its siren, louder as it comes up to run you off the road. A crash crunches
once as a run ends, a bigger crash for a harder hit, and the engine dies. The `--smoke` path and every test are **silent and open no
audio device**, so neither needs sound hardware.

### Cops

Every police car on the road is a cop, and they come on a schedule of their own: one every
minute or so (30 to 90 seconds), at most one at a time. `--cops N` sets how many there can be
at once (`--cops 0` for none) and `--cop-every SECONDS` how often one comes, on average.
A cop cruises in the traffic at a steady pace, slower than most of it, so you come up on it
from behind. It keeps to an edge lane, the left or the right, never the middle; it moves over
only while its lane is an exit's (a cop never takes an exit), and moves back after.

A cop sees ahead of it, in an invisible cone 25° either side of straight ahead and 40 units
long, but only as far across as the lane beside its own. Pass it in its sight and its roof
bar starts flashing red, blue and white (lighting up the road at night), its siren wails,
and it gives chase. On a road of two lanes it sees both, but on a road of three you can
**slip past** in the far lane: once you are clear of where it can see, unseen, that is
**+200**.

A chasing cop slots in right behind you and follows the line you drove, threading the
traffic where you did. But it can only steer and brake as hard as a car can: a car it
cannot get round, it hits, and **crashes**, for **+200**. Thread a gap you only just fit
through (a near miss) with it on your tail, and it cannot follow: it clips one side of the
gap and crashes. Its crash is as wild as yours would be at its speed: thrown up and over,
sparks, the same crunch or smash, and steam, black smoke or flames by how hard it hit. The
wreck plays out on the road as you drive on (don't hit it), and with the last cop out, the
chase is over. A cop's wreck, and the car it hit, can't hurt you: you drive straight
through them.

Then it is all about `Up`:

- **Let go, and it comes for you, when the moment is right.** It waits for an opening: a
  clear lane beside you, from where it is to well ahead of you, with no car in it or right
  beside it. Then, while you are off `Up`, it moves out and comes up level with your back
  corner, in about a second and a half, taps your car there (the PIT maneuver), spins you
  round, and the run ends in a crash. It never forces it: hold `Up`, or let traffic close
  the opening, and it backs off the way it came. Keeping cars around you keeps it off.
- **Keep it up for ten seconds, and you lose it.** Every second of `Up` counts toward
  losing it; every second without counts back down twice as fast, so 8 seconds of it and a
  second off leaves you at 6. At 10 the cop gives up: its lights go dark, the siren dies
  away, it drops back into the traffic, and you get the bonus.
- **Or take an exit.** A cop never follows you off the road: take any ramp and you have lost
  it, for the same bonus. One right on your tail into the exit's lane can't turn off with
  you: it hits the yellow barrels where the road forks, head on, thrown off them as hard as
  any crash, for the crash bonus too.

A cop that has given up a chase never chases you again.

`--chase` begins every run in a chase: a cop is right behind you as you set off, already
after you, and comes back for each replay. Lose it and the run goes on as usual, with the
other cops coming on their schedule; it still counts toward `--cops` until it has dropped
far enough behind to leave the road.

### The rival

Every two minutes or so (one to three), when no cop is about, **the rival** comes: your own
car turned inside out, black with a yellow stripe (or, if you drive the rival's own black
paint, yellow with black stripes, the other way about). It drives faster than any of the
traffic, weaving past it, but still slower than you, so you come up on it. No cop comes
while it is about. `--rival-every SECONDS` sets how often it comes, on average.

Get past it and it gives chase: it slots in behind you and follows your line through the
traffic. It drives better than a cop: quicker to come past and to move over, it looks a
second and a half ahead for the traffic and takes a lane clear of it, never moves over into
a car it couldn't stop for, and brakes in time for a slower car in its way, its brake
lights lit, rather than drive into it. But it doesn't want to run you off the road. It wants
to **brake-check** you:

- **When the moment is right** it speeds up and comes past you a lane over: once it has
  sat on your tail a second, you are keeping to your lane, its lane is clear for as long
  as passing takes, and yours is clear where it will cut in. A car coming into its way
  before it is level with you, and it drops back, to try again a moment later; once level
  with you, it carries on.
- **Past you, it cuts in** a short way ahead (a quarter of a second at your speed), and
  once it has been lined up there for half a second, it stands on its brakes, brake
  lights blazing and horn blaring: down to 70% of its speed in half a second, held for
  half a second, then off again.
- **Do nothing and you drive into it**: an ordinary crash, and the run is over. A tap of
  the brakes in time (within about 0.6 s of its brake lights coming on) gets you clear,
  and so does moving over into another lane.
- **In front of you it keeps to your line**, round the traffic in its way. Boxed in behind
  a slower car, it brakes for it, and then you can drive into it too: get round, or tap
  the brakes.
- **It never gives up.** A second and a quarter after one brake check it tries another,
  cutting across in front of you again if you have moved over; and if you got past it, it
  is back on your tail. Holding `Up` does not lose it. Only a crash ends its chase: take an
  exit, which it follows you into, hitting the barrels at the fork (or, in front of you,
  swerving for it too late into the barrier beside it); thread a gap with it
  right on your tail, and it can't fit through after you; or let a car cut in on it too
  near to stop for. Either way it's **+300**.

`--road-rage` begins every run with the rival right behind you, already after you.

### Time of day

The day has six times: **dawn, morning, noon, afternoon, dusk and night**. Each holds
its colours for a minute of driving and then blends into the next over 20 seconds, so a
full day and night takes eight minutes; meanwhile the sun crosses the sky at a steady
pace, so shadows creep rather than race. A session starts in the afternoon. The clock
runs only while you drive: it stands still on the title and game-over screens and
while a crash plays out, and carries on across a replay, so a session moves through the whole day across
its runs.

After dark the cars' headlight beams light the road, streetlights light pools along
it, tail lights glow, and about three buildings in four have their windows lit. The
lights come up through dusk and go out as night turns to dawn.

`--time-of-day <PHASE>` holds one time of day for the whole session, where `PHASE` is
`dawn`, `morning`, `noon`, `afternoon`, `dusk` or `night`. It works with `--smoke` too.

### Weather

It's the Pacific Northwest, so it is as often cloudy or raining as not. The weather
comes in spells, each of a length of its own:

- **Clear**, for five to seven minutes. Every run begins clear: the weather clears to
  fine over a few seconds as it starts, from whatever it was when the last one ended.
- **Cloudy**, for one to five minutes. The sky greys over, the sun goes in and the
  shadows fade, and the distance draws in a little.
- Then **rain**, more often than not, for two to three minutes, or **clear** again. The
  sky darkens and the mist closes in, the cars put their headlights on, the rain falls
  in streaks (coming at you the faster you go), the road goes dark and shines with the sky, and the tyres throw up spray
  instead of laying marks. At night, lightning flashes in the distance, lighting up the
  sky and everything under it.
- After rain, **clear** again, and if the sun is out, a little rainbow stands along the
  horizon ahead for a minute or so.

Nothing switches at a stroke: clouds roll in and out over 40 seconds, rain builds and
eases over 20, and the road dries a minute after the rain stops. Like the day, the
weather moves only while you drive.

**A wet road is slippery.** The car slides: where it goes lags where it points, the more
the faster it's going. Slowly you'll barely notice; flat out it keeps going the old way
for a moment after you turn and then has to be caught, its tail swinging out; boosted it
drifts for a second or more. Puddles nudge it sideways at speed too. It always settles,
but in the rain it pays to steer early and gently.

`--weather <WEATHER>` begins every run in that weather, already set in, instead of
clearing to fine: `clear`, `cloudy` or `rain`. The weather moves on from there as ever.

`--speed <1-5>` begins every run (replays too) faster than the usual 14 units a second,
and it speeds up from there as ever: `1` is the usual 14, then `2` 22, `3` 30, `4` 37,
and `5` the top speed, 45.

## Road levels

The run starts on level 2, the elevated one-way freeway. Every 700 or so units a road on
the other level crosses it square at an interchange, and the edge lane becomes exit-only,
then leaves as a ramp that turns a right angle onto the crossing road. Stay in it past the
crash cushion at the gore's nose and you take it, and the run slows by half. Going along a
ramp, the car slows to what its turn allows, about 32, however fast the run is.

Traffic takes the exits too. A car in an exit's lane keeps its own speed until the ramp
starts to split off, where the lane's yellow lines part in a V; from there it speeds up, and
by the crash cushion's barrels at the gore it is going your own speed (the run's,
unboosted). It holds that speed for the first 100 feet of the ramp, so it never holds you up
following it off; only then does it ease off along the ramp. Come up behind one in the exit's
lane before the split, though, and it is still as slow as ever.

- **Where an exit goes.** Down from the freeway or up from the ground, an exit on the
  right leads to a two-way road or as likely a one-way one; one on the left only to a
  one-way road (a two-way one there would keep left). A two-way road's exits are on the
  right. So a one-way road has ramps onto two-way roads, and a two-way one has ramps onto
  one-way roads. A road it leads to that is two-way has an entrance back at the same
  interchange; a one-way one's entrance is at the next. A ramp down lands before the gore
  where it meets the road below, and a ramp up reaches the road above's level before the
  gore where it meets that road; either then merges flat as its outer lane.
- **Every kind in turn.** Each kind of road (its level, one-way or two-way) lays its
  interchanges in shuffled rounds, every one of them before any comes round again. So a
  default run meets every kind of road and ramp, whether it drives on or takes the exits.
- **A two-way freeway** has a concrete median barrier with twin lamps, and beyond it its
  other carriageway with the traffic coming the other way.
- **A two-way road's other carriageway** is the mirror of its own across the median, on
  either level: its lanes narrow and come back, its ramps leave and join, with their own
  gores, and the road it crosses is built to match on that side. The traffic coming the
  other way keeps out of its lane where it is gone, and takes its exits.
- **Level 1** is a protected expressway on the ground, walled off from the same city: a
  two-way road has a concrete median with twin lamps and oncoming traffic beyond it.
  Exits climb to crossing roads above, level with them by the gore's nose where they meet,
  then merge flat. Each carriageway of the road above is two lanes wide, its guardrail in
  by a lane, until that nose, so its climbing ramp never runs under it.
- **Woods.** An interchange's open ground, between the road, the road it crosses and their
  ramps, is a Pacific Northwest wood: tall firs and hemlocks, young ones at its edge,
  salal, Oregon grape and sword ferns under them, now and then a nurse log, a stump or a
  mossy boulder, on a dark forest floor. Tall trees stand well back from every road and
  ramp, so they stay in sight. The wood is baked into the ground's own meshes, so it costs
  no more draws than bare grass, and grows the same each time the road is the same.
- **Exit signs.** Where an exit's lane becomes exit-only, 160 before its ramp leaves, a
  sign spans the road overhead, its one panel over the lanes on the exit's side and on it
  an arrow slanting off toward the exit. It hangs just high enough for the camera to pass
  under, and is in sight well before the ramp streams in, so there is time to move over.
  A two-way road's other carriageway has its mirror, facing the traffic coming the other
  way. At night its arrow catches the headlights.
- **Lanes.** Three lanes lose one to an exit and get it back at an entrance; where an exit
  has no entrance with it, the road runs on two lanes, walls, buildings and guardrail in
  by a lane, until the next entrance on that side. Never fewer than two.
- **Coming down to the ground.** On the freeway, the interchange that gives a stretch of
  two lanes its lane back is as often one that brings the freeway itself down to level 1
  (the two in turn): it starts down a little short of the road it crosses (which passes
  under it), is down by the gore past it, and a lane of that road, at the ground's level
  all the way, merges in as the third. It goes on as a road on the ground, one-way or
  two-way as it was.
- **Rising to the freeway.** The other way round, one of the interchanges a road on the
  ground has in turn is where the road itself rises to level 2: its right lane leaves, at
  the ground's level all the way, onto the one-way road it crosses, and the other two
  climb from the gore's nose, over that road, to the freeway's level a little beyond it.
  It goes on as a freeway of two lanes, one-way or two-way as it was, until an interchange
  gives the lane back.

`--level 1` begins the run on the ground, on a two-way road, or a one-way one with
`--one-way`. `--two-way` begins it on a two-way freeway. `--ramp <RAMP>` begins it a few
seconds short of an exit of one kind, in its lane, with that lane clear up to the gore, so
letting go takes it. `RAMP` is `ROAD-SIDE-DESTINATION`: the road it leaves (`2`, the
one-way freeway; `2w`, a two-way one; `1`, a one-way road on the ground; `1w`, a two-way
one), the side its ramp is on, and the road it leads to:

| `RAMP` | Begins on | Its ramp goes |
| --- | --- | --- |
| `2-right-twoway` | the one-way freeway | down to a two-way road |
| `2-right-oneway` | the one-way freeway | down to a one-way road |
| `2-left-oneway` | the one-way freeway | down to a one-way road |
| `2w-right-twoway` | a two-way freeway | down to a two-way road |
| `2w-right-oneway` | a two-way freeway | down to a one-way road |
| `1-right-twoway` | a one-way road on the ground | up to a two-way road |
| `1-right-oneway` | a one-way road on the ground | up to a one-way road |
| `1-left-oneway` | a one-way road on the ground | up to a one-way road |
| `1w-right-twoway` | a two-way road on the ground | up to a two-way road |
| `1w-right-oneway` | a two-way road on the ground | up to a one-way road |

`--descent` begins a run a few seconds short of where the freeway, down to two lanes, comes
down to the ground (`--descent --two-way` on a two-way freeway).
`--ascent` begins one a few seconds short of where a two-way road on the ground splits and
rises (`--ascent --one-way` on a one-way road): stay in the middle lane to climb with it,
or take the right one to leave on the ground.

Each launch lays a road of its own, so its first exit and everything after it differ from
the last; it prints the seed it laid it from (`seed: N`), and `--seed N` drives that road
again. The `--smoke` oracle keeps to one fixed road.

The names `--ramp` took before (`2-left`, `2-right`, `2w-two-way`, `2w-one-way`, `1-right`,
`1-left`) still work.

## The city

The road runs through one district after another, each 700 to 1300 long, half a minute or
so of driving. They come in shuffled rounds of four, every one before any comes round again,
and a run starts in the city. Each is built from its own kit of Kenney's City Kit family,
the same family as the walls and the exit signs:

| District | Its buildings | Its ground |
| --- | --- | --- |
| **Downtown** | Tall offices and glass towers along the road, a row of skyscrapers behind them | dirt all through the blocks |
| **City** | Shops, offices and flats of every height, now and then a tower, a row behind | dirt all through the blocks |
| **Suburbs** | Houses two rows deep, street trees along the road | dirt round each house, lawns between |
| **Industrial** | Factories and warehouses set well back across a field, their yards between them (gas tanks, chimneys, a water tower, a stack of shipping containers), the biggest works behind | a dirt yard round the works |

- **Colourways.** Each building comes in its kit's colourways as well as its own colours
  (the commercial kit's two, the suburban and industrial kits' three), so a street seldom
  repeats. The suburbs' street trees are ordinary leafy trees, a round crown on a brown
  trunk, about as tall as the houses (three of the Nature Kit's), in the fall: most still a
  deep green, a quarter gone yellow, one in ten red, and a few a fresh green (`TREE_FALL`,
  each colour a colourway of the tree, as many times over as its share).
- **Plots.** Buildings stand on plots of two lots along the road (three in the industrial
  district), each set back by its own amount, so a row is never a wall. A building too
  wide for its plot is drawn smaller to fit, and on the inside of a curve, where a plot is
  shorter the further it is from the road, smaller still.
- **Dirt.** Wherever buildings stand, they have worn the grass away: a patch of dirt round
  each plot's buildings, or each house on its own, its edge ragged and fading into the
  grass. Elsewhere the valley floor is grass, a shade of green for each district.
- **Factories** stand 22 or more from the middle of the road, across a field from it, and
  start 150 along the road from where the industrial district begins and stop 150 before it
  ends, so they never stand by the suburbs or the rest of the city.
- **The factories' field** has something lying about in it here and there, in about a
  third of its plots, each on its own patch of dirt: a stack of pallets, planks or girders,
  a pile of bricks, concrete blocks or barriers, a skip, a shipping container, a parked
  lorry, a solar array, or now and then a wind turbine. What is too deep for the strip
  before the factories stands out along the district's ends, where there are none.
- **Walls.** On the ground, the road is walled off from the city: by the suburbs' houses
  with yard fences in the suburbs' own terracotta (a fence on pillars, or a low one you
  see the yards over), all along the industrial district with iron (a fence on concrete posts, or grates), and downtown, in the
  city and wherever nothing stands with the grey wall.
- **Overpasses.** On the freeway you look down from the deck over the rooftops, the
  suburbs' lawns and the factories' yards; on the ground the walls stand between the road
  and the plots.
- **Between districts** the ground's colour and the width of the level valley floor blend
  from one to the next over 60 either side, and an interchange's open ground is a wood
  whatever district it is in.
- **At night** the glass of every building glows, three in four of them lit: the glass is
  found in each kit's colour map by its colour, so the windows are the model's own.

The districts follow from the road's seed, so `--seed N` drives the same city again.

## Code layout

One line per module in [`src/`](src), and what it owns:

| Module | Owns |
| --- | --- |
| [`main.rs`](src/main.rs) | The binary: CLI parsing, the windowed entry (builds the Metal backend and injects it via a factory), and the `--smoke` oracle; in a web page, the web entry (`web.rs`). |
| [`web.rs`](src/web.rs) | The web build's entry (wasm32 only): fetches every file the game loads (listed by `build.rs`), counting them in on the page, reads the flags from the page's address, and starts the game in the page's canvas through the engine's browser host, at no more than 2 device pixels to a CSS pixel; `?perf` wraps the game in a readout of how it runs. Full screen: the settings' FULL SCREEN toggle and the F key ask the browser for it, and leaving it tells the game, which pauses a run. |
| [`asset_root.rs`](src/asset_root.rs) | Finds the `assets/` directory once at startup (`$OFFRAMP_ASSETS`, an installed `share/offramp/assets`, or the checkout; in a web page, `assets/` beside it) and joins asset names onto it. |
| [`files.rs`](src/files.rs) | The game's files, read by path: from disk natively, from the files the page fetched in a web page; a glTF imported from its bytes, and the load-once cache of imported, uploaded scenes every model goes through. |
| [`config.rs`](src/config.rs) | Every tuning constant, grouped by area — lanes/speed/camera, the road's curves, car physics, car fit, asset file names, the city's kits, models and districts, guardrail, terrain, the far city band, HUD, the six times of day, night lights, audio mix. No logic. |
| [`rng.rs`](src/rng.rs) | Deterministic randomness: the seeded SplitMix64 lane PRNG, and the independent per-lot hash that picks cosmetic variants (each traffic car's model and colour, and which buildings light their windows) without perturbing it. |
| [`road.rs`](src/road.rs) | The road's centreline: straights and curves that ease in and out (spirals into and out of each arc), laid ahead from the seed as the session goes and growing sharper over its first ten minutes of driving, never tighter than the car can take at top speed. Every position on the road goes through it. It also lays the interchanges (what crosses, on which side), and when the player takes a ramp it re-lays itself along it, onto the other level, two-way or one-way. |
| [`lanes.rs`](src/lanes.rs) | The lane plan through interchanges: the ramps' shape (a right-angle turn that drops or climbs a level), which lanes are open, exit-only or joinable, the deck's edges, the guardrails and the faces that stop a car, where a ramp's lane carries a car off the road, and taking an exit. |
| [`assets.rs`](src/assets.rs) | glTF import through `stickshift-assets` (load once, share by handle), the fit transforms that place a model on the road, which parts glow after dark and which are clear-coated (by material name), each painted car's bodywork in each of its colours, a model in other colours by swapping two cells of its colour atlas (the rival), the corner lamps a blinker flashes, where a car's headlamps are and how big its footprint is, and the vertex-layout helpers. |
| [`scenery.rs`](src/scenery.rs) | Procedural geometry: the streetlight, built once in `init`, and per stretch of road as it streams in, bent along the road's curve, the road deck and its painted lines, the guardrails, a two-way road's median and other carriageway, the hill terrain and the flat ground, at each interchange the crossing road (on the ground, or on a deck with piers) and the ramps, and the arrow on an exit sign's panel, packed as raw vertex bytes. |
| [`components.rs`](src/components.rs) | The game-side ECS components (`Obstacle`, `TrafficVariant`, `CarPaint`, `Cop`, `Rival`, `Chasing`, `Harmless`, `BuildingVariant`, `WindowLight`, `StreamSlot`, `RoadTag`, `GuardrailTag`, `LotMesh`, `StreetlightTag`) and the `PlacedModel` enum (a traffic car's placement carries its colour, blinker and brake lights). These name game concepts, which is why they live here and not in `stickshift-ecs`. |
| [`city.rs`](src/city.rs) | The roadside city: its districts (downtown, the city, the suburbs, the industrial district) laid along the road from its seed, each district's plots and rows, where each lot of road has its buildings, yard props, street trees and the things in a factories' field, the dirt under them, the wall beside each lot of a road on the ground, along the road's curve (one pure function the stream and the band share), and the **far city band** that draws the buildings of the lots beyond the streaming edge, real models at their real placements, out to 450 along the road, rising out of the ground at its far end, so a building never pops into view. |
| [`daytime.rs`](src/daytime.rs) | The time of day: the six phases, the blend between two looks (the sun along its arc, or a fade through darkness between sun and moon), and the driving-time clock. |
| [`exit_signs.rs`](src/exit_signs.rs) | The exit signs: Kenney's highway gantry over the road where each exit's lane becomes exit-only (and its mirror over a two-way road's other carriageway), read off the road's crossings each frame out to 450 ahead like the far city, one panel over the exit's side (the sign mirrored for an exit on the left) and on it an arrow (built in `scenery.rs`) slanting off toward the exit. |
| [`forest.rs`](src/forest.rs) | The woods on the interchanges' open ground: Kenney's Nature Kit loaded once and recoloured, a grid of places each with room enough from every road, ramp and crossing road for its layer (tall trees well back, young trees and undergrowth at the edge), baked into the terrain chunk it stands in with a dark forest floor under it. |
| [`rival.rs`](src/rival.rs) | The rival's rules: when the next is due, a chase's moves (on the tail, coming past, in front, braking) and when each gives way to the next, the openings it comes past in (the traffic's places over the pass), where it cuts in, and its brake check's speed. Free of the world; `game.rs` spawns, drives and plays the chase, as it does a cop's. |
| [`cops.rs`](src/cops.rs) | The cops' rules: when the next is due, the cone a cop sees in (and its own lane and the next, no further), getting past unseen, a chase's counts (the first cop coming up for the PIT only with an opening and no `Up`, backing off otherwise; ten seconds of `Up` and you lose it, draining twice as fast), the openings, where each chasing cop means to be (in the player's wake, the first moving out and up to its rear quarter), easing there round the traffic, and the roof bar's flash. Free of the world; `game.rs` spawns, drives and plays the chase. |
| [`traffic.rs`](src/traffic.rs) | Traffic that drives: each car's own cruising speed (a share of the player's), following the car ahead (the intelligent driver model), lane changes to pass and on a whim into safe gaps only, blinkers for three drivers in four, brake lights, the long vehicles' and the ambulances' driving (slower, keeping right, out of an exit-only lane), and the rule that traffic never moves into the player. |
| [`vehicle.rs`](src/vehicle.rs) | The car in motion: a kinematic bicycle model in the road's frame, with the road's curvature turning it under the car (wheels that turn at a limited rate, grip that narrows full lock at speed, an assist that straightens the car on a straight), the slide on a wet road, the guardrails, and the car footprints the crash test compares. |
| [`weather.rs`](src/weather.rs) | The weather: clear, cloudy and rain spells and the eased moves between them, how wet the road is, the overcast and rain looks, lightning at night and the rainbow after rain, as the sun and sky and the atmosphere the engine draws. |
| [`autopilot.rs`](src/autopilot.rs) | Built only for the tests and the demo recorder: a driver that plans a lane clear of the traffic ahead and steers there by holding the arrow keys, through the game's own input. |
| [`crack.rs`](src/crack.rs) | The chase camera's cracked lens, braked too long: a spider web of cracks drawn once into an image (jagged cracks from a frosted core, branches off them, rings across them, each a bright edge with a faint shadow) and laid over the screen from where the car is, with a white flash as it cracks. |
| [`crash.rs`](src/crash.rs) | Crashes: how hard a hit is (the speed, weighted by what was hit and how squarely), and the cars in a crash as boxes with mass, spin, height and tilt: impacts that keep momentum (and spin a car hit off its centre), a punch that grows with the hit and throws the cars up and over, landing and lying flat, the guardrails as walls along the curve, played out on the fixed timestep. |
| [`game.rs`](src/game.rs) | `CarRunner`, the `stickshift_core::Game` implementation: steering input (the arrow keys and the touch controls), the state machine, the difficulty ramp, scoring, spare lives and the revive, the day clock and the curves' ramp, streaming the road in lots along it (including where traffic and the cops spawn, and building and freeing each lot's meshes), the chase (cops spotting the player, driving the chasing cops, the PIT and losing them), the rebase bookkeeping, collision with traffic and the guardrails, the traffic step, the chase camera, every sound (the music, traffic and engine beds and what sets off each one-shot), and the wreck's steam, smoke and flames. |
| [`lighting.rs`](src/lighting.rs) | The night lights a frame adds: the player's headlight beams, a chasing cop's flashing roof bar, the streetlights and every traffic car's beam, in priority order, fading in far ahead and inside the renderer's light budget. |
| [`render.rs`](src/render.rs) | The render pass: pushes the time of day's sun and sky and adds the night lights, gathers this frame's transforms from the ECS world, and records the draws grouped by pipeline and texture, with glowing parts emissive after dark. Allocates no GPU resources. |
| [`title.rs`](src/title.rs) | The title a session opens on: when each part of it is up (the engine's logo, the game's sign, the black lifting on the drone's view, the main menu), the fade over to the settings and back, the drone's sway, and the drive-in, from the start key to the player having the car (the car's way up the road, slowing evenly to the run's speed; the camera going over from the drone to the chase; its lens widening). Pure timing and motion; `game.rs` keeps the drone's world and traffic going and points the camera, `hud.rs` draws it. |
| [`wheel.rs`](src/wheel.rs) | A menu as a wheel (the main menu, the showroom's paints): its items round a drum turning through a band, the ones either side smaller and fainter, going round past the last to the first; turned an item at a time by the keys, dragged round by the mouse and settling on the nearest, a tap on an item above or below turning it into the band and one on the band pressing it; easing from item to item. Pure; `hud.rs` draws it, `game.rs` feeds it the input. |
| [`handbook.rs`](src/handbook.rs) | The driver's handbook's words: three sections, each a page, its numbered rules and the road sign pictured beside each. Pure; `hud.rs` sets them on the page. |
| [`pager.rs`](src/pager.rs) | Pages side by side, one shown at a time (the handbook's): turned a page at a time by the keys, swiped across by the mouse and settling on the nearest or, swiped far enough, the next; stopping at the first and the last, giving a little past them; easing from page to page. Pure; `hud.rs` draws it, `game.rs` feeds it the input. |
| [`showroom.rs`](src/showroom.rs) | CARS' showroom (and the driver's handbook's, the same place, its `Room`): the move there and back (looking up from the drone, rising into the sky, the world moving on at the top, coming down still looking up and looking down at the car; the turn between the two ways it looks, made up in the sky), how opaque the main menu and the showroom's signs are, and how the car floats and turns; which paints a best score unlocks, their names and hints. Pure; `game.rs` moves the world and points the camera, `hud.rs` draws the signs. |
| [`save.rs`](src/save.rs) | The save: the best score of any run, the scoreboard (the four best scores of any runs, best first; a tie goes under the earlier run), the paint driven and whether the FPS count is shown, kept from one launch to the next in a small text file in the user's application support folder (in a web page, in its `localStorage`); a missing or unreadable one is a fresh save, and one from before the scoreboard puts its best on it. |
| [`controls.rs`](src/controls.rs) | The touch controls: on the road, a steering wheel in the bottom-right corner and the brake and gas pedals in the bottom-left, in the room under the car at rest, so they never move. A finger touching down on the wheel takes hold of it and turns it by how far it is dragged across, to full lock at the wheel's radius; any other finger holds the pedal it is on, the brake winning over the gas; the mouse, held down, is one more finger. How they are drawn moving: the wheel eased toward the finger's turn or the car's front wheels, each pedal toward down or up. Pure; `game.rs` feeds it the touches and drives on it and the keys alike, and `hud.rs` draws it. |
| [`menu.rs`](src/menu.rs) | The menus' choices (the main menu's DRIVE, HANDBOOK, CARS, SETTINGS and QUIT, no QUIT in a web page, the settings' toggles (FULL SCREEN in a web page, FPS COUNT) and BACK, the pause menu's RESUME and QUIT, the game-over screen's RESTART and QUIT), each menu a wheel of them (`wheel.rs`), and the mouse as a step sees it. Pure; `game.rs` reads the input and does what was pressed, `hud.rs` draws them. |
| [`hud.rs`](src/hud.rs) | The on-screen HUD, laid out as freeway signs: loads the SDF font atlas and the engine's logo and draws the title (the engine's logo, the game's sign and the main menu's buttons, each fading as the title has it), the main menu's and the showroom's wheels, the showroom's signs (CARS, the hint to a locked paint and the U-turn sign), the pause button and the pause menu, the score plate and the spare life's and "×2" signs beside it, the POLICE PURSUIT and ROAD RAGE signs, the touch controls (the steering wheel and the pedals, as they are drawn moving), the game-over plaque and board (the run's score and the scoreboard, the run's own row lit), their night glow, and the screen washes through the engine's 2D overlay seam. Allocation-free, letter-spaced text via `StackStr` + `FontAtlas::layout`. |
| [`signs.rs`](src/signs.rs) | The sign kit the HUD is built from: rounded plates (nine-sliced), key-cap outlines, arrows, the multiplication sign, the spare life's cross, the pictures (a warning diamond, a stop sign's octagon and more), and the discs and rim the steering wheel is built from (the same at any turn, so it turns by where they go) as signed-distance fields generated at startup, and the glow atlas for their night glow. |

## Asset bakers (`examples/`)

Three assets are *derived*, from two one-shot generators. **The generated assets
are committed**, so a clean checkout builds and runs with no asset step — a normal
build never runs these. That is why they are examples: it keeps `image` and `fontdue`
as **dev-dependencies only**, so the shipped binary gains neither an image codec nor
a font parser.

| Example | Produces | From |
| --- | --- | --- |
| [`gen_asphalt`](examples/gen_asphalt.rs) | `assets/road.gltf`, the road's clean asphalt (the photo with its cracks erased and its shading evened out), and `assets/road_wear.gltf`, the worn pieces (cracks, a patch, a sealed crack) the game lays here and there on the road | `assets/asphalt_src.jpg` |
| [`gen_font`](examples/gen_font.rs) | `assets/font.bin` — a self-contained `KFNT` SDF atlas (metrics + distance field) | `assets/font.ttf` |

```sh
cargo run -p offramp --example gen_asphalt
cargo run -p offramp --example gen_font
```

One more example records the demo rather than baking an asset.
[`record_demo`](examples/record_demo.rs) runs the game offscreen through the Metal backend, with
an autopilot steering around traffic and round the curves, and writes PNG frames of one of four
scenes (`cargo run --release -p offramp --example record_demo -- <out-dir> <scene> [seed]`):

- `traffic`: weaving through the city's traffic with `Up` held, into a curve, on an afternoon;
- `rival`: at noon, the rival comes past, cuts in and brake-checks, and the player taps the
  brakes clear;
- `chase`: a police chase at night in the rain, `Up` held to keep the cop off the PIT;
- `crash`: a crash into the traffic at top speed, from just before it.

Each drives its own seeded road (another `seed` drives another), so it records the same clip
every time, and it says if a crash happened in the clip and reports any lights the renderer
could not draw. [`scripts/record-gif.sh`](scripts/record-gif.sh) records them and assembles
each into the README's `docs/images/<scene>.gif` with [`frames_to_gif`](examples/frames_to_gif.rs),
440 pixels wide at 15 frames a second:

```sh
./scripts/record-gif.sh            # all four (macOS, needs a Metal device)
./scripts/record-gif.sh crash      # or some of them
```

[`gen_brand`](examples/gen_brand.rs) renders the brand images on the CPU from the same font and
arrow the HUD draws: the app icon (`docs/brand/icon.png` and `docs/brand/AppIcon.icns`, through
macOS's `iconutil`) and the social banner (`docs/images/banner.png`, the repository's preview
image when a link to it is shared), over a night frame from `record_demo`. The engine has no app-icon hook and the game ships no `.app` bundle yet, so the
`.icns` is ready for one rather than used by the binary.

```sh
cargo run --release -p offramp --example record_demo -- target/night night
cargo run --release -p offramp --example gen_brand -- target/night/frame_0040.png
```

## Asset licences

Everything under [`assets/`](assets) is free to redistribute. Credits below; the
font's full licence text is committed alongside it as `assets/font-OFL.txt`.

| Asset | Source | Licence |
| --- | --- | --- |
| `sports_car.glb` (player, the muscle car, and recoloured, the rival), `car.glb`, `car2.glb`, `police_car.glb`, `suv.glb`, `sports_car2.glb`, `taxi.glb` (traffic) | **Quaternius** car models ([Realistic Car Pack](https://quaternius.itch.io/lowpoly-cars)); in `sports_car.glb`, the body given its own copy of the colour atlas's material, so it alone is clear-coated | CC0 1.0 — public domain, no attribution required |
| `long/box_truck.glb`, `long/truck_trailer.glb`, `long/semi.glb`, `long/school_bus.glb`, `long/bus.glb` (the trucks and buses) | **Quaternius** Truck ([Poly Pizza](https://poly.pizza/m/cXw6oiFtZ8)): the box truck as it is; as the tractor of a box trailer on a drawbar, and (its cab) of a semi-trailer, both trailers built for the game in its colours; and built into the two buses, in the colours of the buses of his LowPoly Public Transport ([OpenGameArt](https://opengameart.org/content/lowpoly-public-transport)): its cab and its box drawn out long (the school bus), and its box alone drawn out long with a flat front (the city bus) | CC0 1.0 — public domain, no attribution required |
| `ambulance.glb` (the ambulances that carry spare lives) | **Quaternius** LowPoly Public Transport's Ambulance ([OpenGameArt](https://opengameart.org/content/lowpoly-public-transport)), converted from its OBJ to glTF, its colours given and its lamps named for the game's glowing materials | CC0 1.0 — public domain, no attribution required |
| `city/commercial/*.glb` (downtown and the city: `building-a`–`n`, `building-skyscraper-a`–`e`, and the colour maps `colormap`, `colourway-a` and `-b`) | **Kenney** City Kit (Commercial) 2.1 ([kenney.nl](https://kenney.nl/assets/city-kit-commercial)), its colour maps on quads, each model with a 1-pixel placeholder in their place | CC0 1.0 — public domain, no attribution required |
| `city/suburban/*.glb` (the suburbs: `building-type-a`–`u`, and the colour maps `colormap`, `colourway-a`–`c`) | **Kenney** City Kit (Suburban) 2.0 ([kenney.nl](https://kenney.nl/assets/city-kit-suburban)), the same | CC0 1.0 — public domain, no attribution required |
| `city/industrial/*.glb` (the industrial district: `building-a`–`t`, `chimney-large`, `chimney-medium`, `detail-tank`, `detail-tank-large`, `water-tower`, `shipping-container-a`–`c`, and in its field `solar-panel-landscape-group` and `windmill`, and the colour maps `colormap`, `colourway-a`–`c`) | **Kenney** City Kit (Industrial) 2.0 ([kenney.nl](https://kenney.nl/assets/city-kit-industrial)), the same | CC0 1.0 — public domain, no attribution required |
| `wall.glb` (the grey wall along the road on the ground: downtown, in the city, and where nothing stands) | **Kenney** City Kit (Suburban) 2.0, its `fence` model, with its colour map turned grey and embedded ([kenney.nl](https://kenney.nl/assets/city-kit-suburban)) | CC0 1.0 — public domain, no attribution required |
| `walls/yard.glb`, `yard-low.glb` (the yard fences by the suburbs) | **Kenney** City Kit (Suburban) 2.0 ([kenney.nl](https://kenney.nl/assets/city-kit-suburban)): its `fence`, and one of the two runs of its `fence-low`, turned to run along the road, in the kit's own colours, their colour map embedded | CC0 1.0 — public domain, no attribution required |
| `walls/fence.glb`, `grate.glb` (the iron walls by the factories) | **Kenney** Retro Urban Kit 2.0 ([kenney.nl](https://www.kenney.nl)): its `wall-fence`, and two of its `wall-c-flat` side by side, their textures embedded and their see-through bars made iron bars | CC0 1.0 — public domain, no attribution required |
| `city/retro/*.glb` (what lies about in the factories' field: `truck-grey`, `pallet`, `planks`, `detail-bricks-type-a`, `detail-block`, `detail-beam`, `detail-dumpster-closed`, `detail-barrier-strong-type-a`) | **Kenney** Retro Urban Kit 2.0 ([kenney.nl](https://www.kenney.nl)), their textures embedded | CC0 1.0 — public domain, no attribution required |
| `sign_highway.glb` (the exit signs over the road) | **Kenney** City Kit (Roads) 2.2, its `sign-highway` model, its left panel taken off and its colour map embedded ([kenney.nl](https://kenney.nl/assets/city-kit-roads)) | CC0 1.0 — public domain, no attribution required |
| `city/trees/*.glb` (the suburbs' street trees: `tree_default`, `tree_small`, `tree_simple`) | **Kenney** Nature Kit 2.1 ([kenney.nl](https://kenney.nl/assets/nature-kit)), their bark recoloured in the files to the woods' brown, their leaves painted in code in the fall's colours | CC0 1.0 — public domain, no attribution required |
| `forest/*.glb` (the woods on the interchanges' open ground: `tree_pineTallA`–`D`, `tree_pineSmallC`, `plant_bush`, `plant_bushLarge`, `plant_flatTall`, `plant_flatShort`, `log_large`, `stump_old`, `rock_largeA`) | **Kenney** Nature Kit 2.1 ([kenney.nl](https://kenney.nl/assets/nature-kit)), recoloured in code to a northwest wood's | CC0 1.0 — public domain, no attribution required |
| `engine_logo.gltf`, a quad wearing the logo, its PNG embedded (the title's opening) | **Stick Shift Engine**'s logo, its `docs/images/logo-dark.svg` ([StickShiftEngine](https://github.com/parsabee/StickShiftEngine)) rendered 1024 pixels wide on clear | Apache License 2.0, as the engine is |
| `asphalt_src.jpg` (baked into `road.gltf` and `road_wear.gltf`) | **Poly Haven** [`asphalt_02`](https://polyhaven.com/a/asphalt_02) diffuse | CC0 1.0 — public domain, no attribution required |
| `font.ttf` (baked into `font.bin`) | **Overpass** ExtraBold, © 2021 The Overpass Project Authors ([RedHatOfficial/Overpass](https://github.com/RedHatOfficial/Overpass)) | SIL Open Font License 1.1 — see `assets/font-OFL.txt` |
| `runner_loop.wav` (music) | Generated for this project with **Claude** (Anthropic) | CC0 1.0 — public domain, no attribution required |
| `showroom_jazz.wav` (the showroom's music) | Generated for this project with **Claude** (Anthropic): `runner_loop.wav`'s melody and chords arranged as smooth jazz and synthesised note by note (no samples) | CC0 1.0 — public domain, no attribution required |
| `traffic_ambience.wav` | "standing on overpass above highway traffic (seamless)" by **msx2plus** ([Freesound 678350](https://freesound.org/s/678350/)) | CC0 1.0 — public domain, no attribution required |
| `engine_hum.wav` | "S008_Engine_Medium_Rev_Mono" by **Pól** ([Freesound 385931](https://freesound.org/s/385931/)) | CC0 1.0 — public domain, no attribution required |
| `engine_roar.wav` | "S007_Engine_High_Rev_Mono" by **Pól** ([Freesound 385932](https://freesound.org/s/385932/)) | CC0 1.0 — public domain, no attribution required |
| `tyre_chirp_1.wav` | "Car peels off" by **therisingorder** ([Freesound 271337](https://freesound.org/s/271337/)) | CC0 1.0 — public domain, no attribution required |
| `tyre_chirp_2.wav` | "Chrysler LHS tire squeal 03" by **audible-edge** ([Freesound 71738](https://freesound.org/s/71738/)) | CC0 1.0 — public domain, no attribution required |
| `tyre_chirp_3.wav` | "Chrysler LHS tire squeal 01" by **audible-edge** ([Freesound 71736](https://freesound.org/s/71736/)) | CC0 1.0 — public domain, no attribution required |
| `tyre_skid_1.wav`, `tyre_skid_2.wav`, `tyre_skid_3.wav` | "Screeching Tires #1", "#2" and "#3" by **Dorian CLAIR** (BigSoundBank [2368](https://bigsoundbank.com/screeching-tires-1-s2368.html), [2369](https://bigsoundbank.com/screeching-tires-2-s2369.html), [2370](https://bigsoundbank.com/screeching-tires-3-s2370.html)) | CC0 1.0 — public domain, no attribution required |
| `horn_1.wav` | "JM_TRANSPORT_EXT_Horn 01a - Car_Short_Mini Countryman" by **Julien_Matthey** ([Freesound 436589](https://freesound.org/s/436589/)) | CC0 1.0 — public domain, no attribution required |
| `horn_2.wav` | "Car Honking" by **MicktheMicGuy** ([Freesound 434878](https://freesound.org/s/434878/)) | CC0 1.0 — public domain, no attribution required |
| `pass_by.wav` (the car going by the drone on the title) | "Car Passing 50km/h #12" by **Joseph SARDIN** ([BigSoundBank 2996](https://bigsoundbank.com/car-passing-50km-h-12-s2996.html)): its pass cut out, sped up by half and made mono | CC0 1.0 — public domain, no attribution required |
| `horn_3.wav` | "Recent Car Horn #7" by **Joseph SARDIN** ([BigSoundBank](https://bigsoundbank.com/recent-car-horn-7-s0969.html)) | CC0 1.0 — public domain, no attribution required |
| `bump.wav` | "Car_Door_Hit.wav" by **mickyman5000** ([Freesound 340539](https://freesound.org/s/340539/)) | CC0 1.0 — public domain, no attribution required |
| `crash_low.wav` | "Crash.wav" by **CogFireStudios** ([Freesound 420356](https://freesound.org/s/420356/)) | CC0 1.0 — public domain, no attribution required |
| `crash_high.wav` | "Car Crash" by **squareal** ([Freesound 237375](https://freesound.org/s/237375/)) | CC0 1.0 — public domain, no attribution required |
| `siren.wav` | "Whelen Wail.wav" by **Jefflix** ([Freesound 157867](https://freesound.org/s/157867/)), three cycles cut into a seamless loop | CC0 1.0 — public domain, no attribution required |

The credits above are given as courtesy; the CC0 assets impose no attribution
requirement. Only the OFL font ships with a licence file, because only the OFL
requires one.

The music, `runner_loop.wav` and `showroom_jazz.wav`, is original to this project: it was
generated with Claude at the project author's direction, contains no third-party samples, and is
dedicated to the public domain under
[CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) — to the extent any
copyright exists in it, it is waived.

Every other sound is a recording its author dedicated to the public domain under
CC0 1.0 on [Freesound](https://freesound.org) or [BigSoundBank](https://bigsoundbank.com),
credited above. Each was cut from its source, faded, mixed down (to mono for all
but the crashes and the bump), peak-normalised and converted to 16-bit 44.1 kHz WAV
for the game; the loops (traffic, engine) had their ends crossfaded into their
starts.

---

## Licences

Copyright (c) 2026 Parsa Bagheri.

Offramp is free software: you can redistribute it and/or modify it under the terms of the
GNU General Public License as published by the Free Software Foundation, either version 3
of the License, or (at your option) any later version. It is distributed in the hope that
it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See [LICENSE](LICENSE) for the full
text. Each source file says so in its header (`SPDX-License-Identifier: GPL-3.0-or-later`).

The engine, [Stick Shift Engine](https://github.com/parsabee/StickShiftEngine), is Apache-2.0,
which the GPL v3 can take in; a build of the game that is distributed must carry the engine's
licence and its notices too. The assets keep the licences listed above ([Asset
licences](#asset-licences)): they are not under the GPL.
