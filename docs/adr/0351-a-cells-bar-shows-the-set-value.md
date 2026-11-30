# 0351. A cell's bar shows the set value

- **Status:** Proposed (would supersede in part [0152](0152-numbers-show-the-set-value-modulation-is-a-ghost.md): "Cell bars stay live (modulated)", and "other pages show modulation in their bars and mod ring")
- **Deciders:** project owner (asked), firmware

## Context
0152 gave every number its set value and left the bars modulated, so a cell with a route says two things: its number what is stored, its bar where a stand-in modulation has it now (VEL at 1, a B envelope at ½, each LFO its display's own). The bar moves though no note plays, and a turn can look as if it did nothing. 0152 left the split to private #627, for a mechanical reason: the cells' redraw key and their draw must read one array.

## Decision
- **A cell's bar and the focus band's gauge show the set value, eased** as they ease a turn. Cells, numbers, bars and gauges then say one thing.
- **Modulation shows where it did beside them:** the route's amount under the cell's bar, FLT's mark (0152), and the page's viz, which stays live.
- **One array:** the cells and the focus band are drawn from `renderer.set` and keyed on it.

## Alternatives considered
- **Bars at the set value on FLT alone** (it has a mark): one line less, and the same cell would read two ways on two pages.
- **A grey tick on the bar at the modulated value:** it keeps the motion, but it is a stand-in's, not a voice's, and it costs a second value a cell in the key and bank 1, which is frozen.
- **Numbers live too:** what 0152 undid.

## Consequences
- Nothing in the cells moves by itself. Off FLT, a page whose viz doesn't draw the routed parameter shows the route's amount and no motion.
- Two goldens re-recorded, the two with a routed cell: `flt_clean_lfo`, `amp_vel_live`.
- Its commits (the five naming private #627) stand alone: not accepted, they are dropped and 0152 stands.

## Sources
- private #575, private #626, private #627; ADR 0143, 0152, 0198.
- `chimera-core/src/ui/{render,renderer,renderer/cells}.rs`, `chimera-core/tests/flt_mod_mark_test.rs`.
