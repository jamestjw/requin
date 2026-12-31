use std::cmp::Reverse;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::thread::Builder;
use std::time::{Duration, Instant};

use arrayvec::ArrayVec;

use crate::correction::Corrections;
use crate::history::{EarlierMoves, History, PieceTo};
use crate::movegen::{self, MoveList, Wanted};
use crate::movepick::{self, Killers, MovePicker, Picked, Ranked, Stage};
use crate::nnue::{Accumulators, Network};
use crate::position::{Line, Position};
use crate::syzygy::{Tablebase, Wdl};
use crate::time::{Budget, soft_scale};
use crate::tt::{Bound, Entry, TranspositionTable};
use crate::types::{
    DRAW, INFINITE, MATE, MATE_IN_MAX_PLY, MAX_PLY, Move, PieceType, TB_WIN, TB_WIN_IN_MAX_PLY,
};

const ASPIRATION_WINDOW: i32 = 120;
const TICKS_PER_CHECK: u32 = 2048;

const NULL_MOVE_REDUCTION: i32 = 3;
const REVERSE_FUTILITY_MAX_DEPTH: i32 = 6;
const REVERSE_FUTILITY_MARGIN: i32 = 174;
const LATE_MOVE_MIN_DEPTH: i32 = 3;
const LATE_MOVE_MIN_INDEX: usize = 3;
const LATE_MOVE_HISTORY_PER_PLY: i32 = 5400;
const LATE_MOVE_HISTORY_MAX_PLIES: i32 = 3;
const LATE_QUIET_PRUNING_DEPTH: i32 = 2;
const LATE_QUIET_PRUNING_INDEX: usize = 4;
const LOSING_MOVE_MAX_DEPTH: i32 = 8;
const FUTILITY_MAX_DEPTH: i32 = 8;
const FUTILITY_MAX_REDUCED_DEPTH: i32 = 5;

const QUIESCENCE_CHECKS: CheckPlies = CheckPlies {
    quiet_checks: 2,
    evasions: 1,
};
const QUIESCENCE_DELTA_MARGIN: i32 = PieceType::Queen.value() + PieceType::Pawn.value();

static LATE_MOVE_REDUCTIONS: LazyLock<Box<[[u8; 256]; MAX_PLY + 1]>> = LazyLock::new(|| {
    let mut table = Box::new([[0; 256]; MAX_PLY + 1]);
    for (depth, row) in table.iter_mut().enumerate().skip(1) {
        for (index, reduction) in row.iter_mut().enumerate().skip(1) {
            let growth = (depth as f64).ln() * (index as f64).ln() / 2.4;
            *reduction = ((0.82 + growth) as usize).clamp(1, 8).min(depth - 1) as u8;
        }
    }
    table
});

fn depth_reduction(depth: i32, index: usize) -> i32 {
    if depth < LATE_MOVE_MIN_DEPTH || index < LATE_MOVE_MIN_INDEX {
        return 0;
    }
    LATE_MOVE_REDUCTIONS[(depth as usize).min(MAX_PLY)][index.min(255)].into()
}

fn late_move_reduction(
    pos: &Position,
    m: Move,
    history: i32,
    depth: i32,
    index: usize,
    is_pv: bool,
) -> i32 {
    let reduction = depth_reduction(depth, index);
    if reduction == 0 || !pos.is_quiet(m) || pos.in_check() {
        return 0;
    }
    let history_plies = (history / LATE_MOVE_HISTORY_PER_PLY)
        .clamp(-LATE_MOVE_HISTORY_MAX_PLIES, LATE_MOVE_HISTORY_MAX_PLIES);
    (reduction - history_plies - i32::from(is_pv)).clamp(0, depth - 1)
}

fn futility_margin(depth: i32, index: usize) -> Option<i32> {
    let reduced_depth = (depth - 1 - depth_reduction(depth, index)).max(0);
    (reduced_depth <= FUTILITY_MAX_REDUCED_DEPTH).then_some(29 + 93 * reduced_depth)
}

fn futility_bonus(history: i32) -> i32 {
    history * 21 / 1000
}

pub struct Stopped;

#[derive(Clone, Copy)]
struct CheckPlies {
    quiet_checks: i32,
    evasions: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Node {
    Principal,
    ParentWindow,
    NullWindow,
}

#[derive(Clone, Copy)]
struct Window {
    alpha: i32,
    beta: i32,
}

impl Window {
    const EVERYTHING: Window = Window {
        alpha: -INFINITE,
        beta: INFINITE,
    };

    fn above(alpha: i32) -> Window {
        Window {
            alpha,
            beta: alpha + 1,
        }
    }

    fn is_null(self) -> bool {
        self.beta - self.alpha <= 1
    }

    fn for_opponent(self) -> Window {
        Window {
            alpha: -self.beta,
            beta: -self.alpha,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Counts {
    pub main_nodes: u64,
    pub quiescence_nodes: u64,
    pub table_probes: u64,
    pub table_hits: u64,
    pub tablebase_hits: u64,
    pub cutoffs: u64,
}

impl Counts {
    pub fn nodes(&self) -> u64 {
        self.main_nodes + self.quiescence_nodes
    }

    fn fields(&self) -> [u64; 6] {
        [
            self.main_nodes,
            self.quiescence_nodes,
            self.table_probes,
            self.table_hits,
            self.tablebase_hits,
            self.cutoffs,
        ]
    }

    fn plus(&self, other: [u64; 6]) -> Counts {
        let mut sums = self.fields();
        for (sum, count) in sums.iter_mut().zip(other) {
            *sum += count;
        }
        let [
            main_nodes,
            quiescence_nodes,
            table_probes,
            table_hits,
            tablebase_hits,
            cutoffs,
        ] = sums;
        Counts {
            main_nodes,
            quiescence_nodes,
            table_probes,
            table_hits,
            tablebase_hits,
            cutoffs,
        }
    }
}

#[derive(Default)]
struct SharedCounts([AtomicU64; 6]);

impl SharedCounts {
    fn publish(&self, counts: &Counts) {
        for (shared, count) in self.0.iter().zip(counts.fields()) {
            shared.store(count, Relaxed);
        }
    }

    fn read(&self) -> [u64; 6] {
        self.0.each_ref().map(|count| count.load(Relaxed))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FailHighs {
    pub by_stage: [u64; Stage::ALL.len()],
    pub by_index: [u64; 6],
    pub by_depth: [u64; MAX_PLY + 1],
}

impl FailHighs {
    pub const NONE: FailHighs = FailHighs {
        by_stage: [0; Stage::ALL.len()],
        by_index: [0; 6],
        by_depth: [0; MAX_PLY + 1],
    };

    fn record(&mut self, stage: Stage, index: usize, depth: i32) {
        let bucket = match index {
            0..=2 => index,
            3..=4 => 3,
            5..=8 => 4,
            _ => 5,
        };
        self.by_stage[stage as usize] += 1;
        self.by_index[bucket] += 1;
        self.by_depth[(depth as usize).min(MAX_PLY)] += 1;
    }

    pub fn add(&mut self, other: &FailHighs) {
        let add = |totals: &mut [u64], counts: &[u64]| {
            for (total, count) in totals.iter_mut().zip(counts) {
                *total += count;
            }
        };
        add(&mut self.by_stage, &other.by_stage);
        add(&mut self.by_index, &other.by_index);
        add(&mut self.by_depth, &other.by_depth);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Diagnostics {
    pub reductions: u64,
    pub reduction_retries: u64,
    pub aspiration_retries: u64,
    pub aspiration_nodes: u64,
    pub fail_highs: FailHighs,
}

#[derive(Clone, Debug)]
pub struct Info {
    pub depth: i32,
    pub deepest_ply: usize,
    pub score: i32,
    pub pv: Vec<Move>,
    pub counts: Counts,
    pub elapsed: Duration,
    pub diagnostics: Diagnostics,
}

pub struct Limits {
    pub depth: i32,
    pub budget: Option<Budget>,
}

impl Limits {
    pub fn depth(depth: i32) -> Limits {
        Limits {
            depth,
            budget: None,
        }
    }
}

#[derive(Default)]
pub struct Signals {
    pub cancel: AtomicBool,
    pub pondering: AtomicBool,
}

pub struct Engine<'a> {
    pub network: &'a Network,
    pub table: &'a TranspositionTable,
    pub corrections: &'a Corrections,
    pub tablebase: &'a Tablebase,
    pub signals: &'a Signals,
}

struct Search<'a> {
    engine: &'a Engine<'a>,
    limits: Limits,
    start: Instant,
    helpers: Vec<SharedCounts>,
    tablebase_below_root: Option<&'a Tablebase>,
}

impl Search<'_> {
    fn is_pondering(&self) -> bool {
        self.engine.signals.pondering.load(Relaxed)
    }

    fn is_over_hard_limit(&self) -> bool {
        self.limits
            .budget
            .is_some_and(|budget| self.start.elapsed() >= budget.hard)
    }
}

impl Engine<'_> {
    pub fn best_move(
        &self,
        root: &(Position, Line),
        limits: Limits,
        histories: &mut [History],
        on_info: &mut dyn FnMut(&Info),
    ) -> Option<Move> {
        let (history, helper_histories) = histories
            .split_first_mut()
            .expect("a search has at least one thread");
        assert!((1..=MAX_PLY as i32).contains(&limits.depth));
        let start = Instant::now();
        let mut moves = movegen::legal(&root.0);
        moves.reverse();
        if moves.is_empty() {
            return None;
        }
        let best_in_tables = self.tablebase.best_root_moves(root, &moves);
        let (root_moves, tablebase_below_root, root_tablebase_hits) = match &best_in_tables {
            Some(best) => (best.as_slice(), None, moves.len() as u64),
            None => (moves.as_slice(), Some(self.tablebase), 0),
        };
        let search = Search {
            engine: self,
            limits,
            start,
            helpers: helper_histories
                .iter()
                .map(|_| SharedCounts::default())
                .collect(),
            tablebase_below_root,
        };
        std::thread::scope(|scope| {
            for (counts, history) in search.helpers.iter().zip(helper_histories) {
                let (search, root) = (&search, root.clone());
                let help = move || {
                    Worker::new(search, root, history, Some(counts)).deepen(root_moves, None);
                };
                if let Err(error) = Builder::new().spawn_scoped(scope, help) {
                    eprintln!("Cannot start all search threads: {error}");
                    break;
                }
            }
            let mut main = Worker::new(&search, root.clone(), history, None);
            main.counts.tablebase_hits = root_tablebase_hits;
            let best = main.deepen(root_moves, Some(on_info));
            self.signals.cancel.store(true, Relaxed);
            Some(best)
        })
    }
}

struct RootResult {
    best_move: Move,
    best_score: i32,
    best_effort: f64,
    scores: Vec<(Move, i32)>,
}

struct Worker<'a> {
    search: &'a Search<'a>,
    root: Position,
    line: Line,
    table: &'a TranspositionTable,
    corrections: &'a Corrections,
    accumulators: Accumulators<'a>,
    history: &'a mut History,
    killers: [Killers; MAX_PLY],
    moves_played: [Option<PieceTo>; MAX_PLY],
    shared_counts: Option<&'a SharedCounts>,
    counts: Counts,
    deepest_ply: usize,
    diagnostics: Diagnostics,
    iteration: i32,
    ticks: u32,
    moves_on_ponderhit: bool,
}

impl<'a> Worker<'a> {
    fn new(
        search: &'a Search<'a>,
        (root, line): (Position, Line),
        history: &'a mut History,
        shared_counts: Option<&'a SharedCounts>,
    ) -> Worker<'a> {
        Worker {
            search,
            table: search.engine.table,
            corrections: search.engine.corrections,
            accumulators: Accumulators::new(search.engine.network, &root),
            root,
            line,
            history,
            killers: [const { ArrayVec::new_const() }; MAX_PLY],
            moves_played: [None; MAX_PLY],
            shared_counts,
            counts: Counts::default(),
            deepest_ply: 0,
            diagnostics: Diagnostics {
                reductions: 0,
                reduction_retries: 0,
                aspiration_retries: 0,
                aspiration_nodes: 0,
                fail_highs: FailHighs::NONE,
            },
            iteration: 0,
            ticks: 0,
            moves_on_ponderhit: false,
        }
    }

    fn deepen(&mut self, moves: &[Move], mut on_info: Option<&mut dyn FnMut(&Info)>) -> Move {
        let mut moves = moves.to_vec();
        let mut best_move = moves[0];
        let mut stability = 0;
        let mut previous_scores: Vec<i32> = Vec::new();
        for depth in 1.. {
            self.iteration = depth;
            let Ok(result) = self.search_iteration(previous_scores.last().copied(), &moves) else {
                break;
            };
            match (self.shared_counts, &mut on_info) {
                (Some(shared), _) => shared.publish(&self.counts),
                (None, Some(on_info)) => on_info(&self.info(&result)),
                (None, None) => {}
            }
            stability = if depth > 1 && result.best_move == best_move {
                stability + 1
            } else {
                0
            };
            best_move = result.best_move;
            if self.is_finished(&result) {
                break;
            }
            if self.is_over_soft_limit(&result, stability, &previous_scores) {
                if !self.search.is_pondering() {
                    break;
                }
                self.moves_on_ponderhit = true;
            }
            previous_scores.push(result.best_score);
            let mut scores = result.scores;
            scores.sort_by_key(|&(_, score)| Reverse(score));
            moves = scores.into_iter().map(|(m, _)| m).collect();
        }
        best_move
    }

    fn is_finished(&self, result: &RootResult) -> bool {
        let depth = self.iteration;
        let mate_distance = MATE - result.best_score.abs();
        let is_proven_mate = result.best_score.abs() > MATE_IN_MAX_PLY && mate_distance <= depth;
        depth >= self.search.limits.depth
            || is_proven_mate
            || self.search.engine.signals.cancel.load(Relaxed)
    }

    fn is_over_soft_limit(
        &self,
        result: &RootResult,
        stability: u32,
        previous_scores: &[i32],
    ) -> bool {
        let (Some(budget), None) = (self.search.limits.budget, self.shared_counts) else {
            return false;
        };
        let scale = match previous_scores {
            [.., earlier, _, _] if self.iteration >= 5 && budget.soft < budget.hard => {
                soft_scale(stability, earlier - result.best_score, result.best_effort)
            }
            _ => 1.0,
        };
        let expected_after_next_depth = 2.0 * self.search.start.elapsed().as_secs_f64();
        expected_after_next_depth >= scale * budget.soft.as_secs_f64()
    }

    fn info(&mut self, result: &RootResult) -> Info {
        let counts = self
            .search
            .helpers
            .iter()
            .fold(self.counts, |total, helper| total.plus(helper.read()));
        Info {
            depth: self.iteration,
            deepest_ply: self.deepest_ply,
            score: result.best_score,
            pv: self.principal_variation(result.best_move),
            counts,
            elapsed: self.search.start.elapsed().max(Duration::from_micros(1)),
            diagnostics: self.diagnostics,
        }
    }

    fn principal_variation(&mut self, first: Move) -> Vec<Move> {
        let mut pv = vec![first];
        let mut pos = self.root.play(first, &mut self.line);
        while pv.len() < self.iteration as usize && pos.rule50() < 100 && !pos.is_threefold() {
            let entry = self.table.probe(pos.key());
            let Some(m) = entry
                .and_then(|entry| entry.best_move)
                .filter(|&m| pos.is_playable(m))
            else {
                break;
            };
            pv.push(m);
            pos = pos.play(m, &mut self.line);
        }
        pv
    }

    fn search_iteration(
        &mut self,
        previous_score: Option<i32>,
        moves: &[Move],
    ) -> Result<RootResult, Stopped> {
        if let Some(score) = previous_score {
            let window = Window {
                alpha: score - ASPIRATION_WINDOW,
                beta: score + ASPIRATION_WINDOW,
            };
            let before = self.counts.nodes();
            let result = self.search_root(window, moves)?;
            if window.alpha < result.best_score && result.best_score < window.beta {
                return Ok(result);
            }
            self.diagnostics.aspiration_retries += 1;
            self.diagnostics.aspiration_nodes += self.counts.nodes() - before;
        }
        self.search_root(Window::EVERYTHING, moves)
    }

    fn search_root(&mut self, window: Window, moves: &[Move]) -> Result<RootResult, Stopped> {
        if self.shared_counts.is_none() {
            self.table.new_search();
        }
        let depth = self.iteration;
        let start_nodes = self.counts.nodes();
        let mut best_move = moves[0];
        let mut best_score = -INFINITE;
        let mut best_nodes = 0;
        let mut scores = Vec::with_capacity(moves.len());
        for (index, &m) in moves.iter().enumerate() {
            let before = self.counts.nodes();
            let score = if index == 0 {
                self.search_root_move(m, depth, window, Node::Principal)?
            } else {
                let window = Window {
                    alpha: best_score,
                    ..window
                };
                let above = Window::above(best_score);
                let reduction = if best_score > MATE_IN_MAX_PLY {
                    0
                } else {
                    let history = self.history.quiet(&self.root, m, EarlierMoves::default());
                    late_move_reduction(&self.root, m, history, depth, index, true)
                };
                let mut score =
                    self.search_root_move(m, depth - reduction, above, Node::NullWindow)?;
                if reduction > 0 && score > best_score {
                    score = self.search_root_move(m, depth, above, Node::NullWindow)?;
                }
                if score > best_score && !window.is_null() {
                    score = self.search_root_move(m, depth, window, Node::Principal)?;
                }
                score
            };
            scores.push((m, score));
            if index == 0 || score > best_score {
                best_move = m;
                best_score = score;
                best_nodes = self.counts.nodes() - before;
            }
        }
        let total_nodes = (self.counts.nodes() - start_nodes).max(1);
        Ok(RootResult {
            best_move,
            best_score,
            best_effort: best_nodes as f64 / total_nodes as f64,
            scores,
        })
    }

    fn search_root_move(
        &mut self,
        m: Move,
        depth: i32,
        window: Window,
        node: Node,
    ) -> Result<i32, Stopped> {
        self.moves_played[0] = Some(PieceTo::new(&self.root, m));
        let child = self.root.play(m, &mut self.line);
        self.accumulators.enter(1, child.change());
        Ok(-self.search(&child, depth - 1, window.for_opponent(), 1, node)?)
    }

    fn evaluate(&mut self, ply: usize, pos: &Position) -> i32 {
        #[cfg(feature = "bundled")]
        if let Some(score) = crate::endgame::bishop_knight_mate_score(pos) {
            return score;
        }
        self.accumulators.evaluate(ply, pos)
    }

    fn tick(&mut self, ply: usize) -> Result<(), Stopped> {
        self.deepest_ply = self.deepest_ply.max(ply);
        self.ticks += 1;
        if self.ticks.is_multiple_of(TICKS_PER_CHECK) {
            if let Some(shared) = self.shared_counts {
                shared.publish(&self.counts);
            }
            let is_out_of_time = self.moves_on_ponderhit || self.search.is_over_hard_limit();
            let is_stopped = self.search.engine.signals.cancel.load(Relaxed)
                || is_out_of_time && !self.search.is_pondering();
            let has_a_move_to_play = self.iteration > 1;
            if has_a_move_to_play && is_stopped {
                return Err(Stopped);
            }
        }
        Ok(())
    }

    fn earlier_moves(&self, ply: usize) -> EarlierMoves {
        let played = |plies_ago| self.moves_played[ply.checked_sub(plies_ago)?];
        EarlierMoves {
            opponent: played(1),
            own: played(2),
        }
    }

    fn search_move(
        &mut self,
        pos: &Position,
        m: Move,
        depth: i32,
        window: Window,
        ply: usize,
        node: Node,
    ) -> Result<i32, Stopped> {
        self.table.prefetch(pos.approximate_key_after(m));
        self.moves_played[ply] = Some(PieceTo::new(pos, m));
        let child = pos.play(m, &mut self.line);
        self.accumulators.enter(ply + 1, child.change());
        Ok(-self.search(&child, depth - 1, window.for_opponent(), ply + 1, node)?)
    }

    fn search(
        &mut self,
        pos: &Position,
        depth: i32,
        mut window: Window,
        ply: usize,
        node: Node,
    ) -> Result<i32, Stopped> {
        self.counts.main_nodes += 1;
        self.tick(ply)?;
        if pos.is_draw(ply) {
            return Ok(DRAW);
        }
        if ply >= MAX_PLY {
            return Ok(self.evaluate(ply, pos));
        }
        let tablebase = self.search.tablebase_below_root;
        if let Some(wdl) = tablebase.and_then(|tablebase| tablebase.probe(pos)) {
            self.counts.tablebase_hits += 1;
            return Ok(tablebase_score(pos, ply, wdl));
        }

        let is_pv = node == Node::Principal;
        let in_check = pos.in_check();
        let depth = if in_check && ply < 2 * self.iteration as usize {
            depth + 1
        } else {
            depth
        };

        self.counts.table_probes += 1;
        let key = pos.key();
        let entry = self.table.probe(key);
        if let Some(entry) = entry {
            self.counts.table_hits += 1;
            if !is_pv
                && entry.depth >= depth
                && let Some(score) = cutoff_score(&entry, window, ply)
            {
                return Ok(score);
            }
        }

        let eval = (!in_check).then(|| {
            entry
                .and_then(|entry| entry.eval)
                .unwrap_or_else(|| self.evaluate(ply, pos))
        });
        if depth <= 0 {
            return self.quiescence(pos, window, ply, QUIESCENCE_CHECKS, eval);
        }

        let corrected_eval = eval.map(|eval| self.corrections.correct(pos, eval));
        let has_non_pawn_material = pos.has_non_pawn_material(pos.side_to_move());
        if let Some(eval) = corrected_eval
            && !is_pv
            && has_non_pawn_material
        {
            let eval = entry.map_or(eval, |entry| refine_eval(eval, &entry, ply));
            if depth <= REVERSE_FUTILITY_MAX_DEPTH
                && window.beta > -MATE_IN_MAX_PLY
                && eval >= window.beta + REVERSE_FUTILITY_MARGIN * depth
            {
                return Ok(window.beta);
            }
            if depth >= NULL_MOVE_REDUCTION && eval >= window.beta {
                self.moves_played[ply] = None;
                let child = pos.play_null(&mut self.line);
                self.accumulators.enter(ply + 1, child.change());
                let depth = depth - 1 - NULL_MOVE_REDUCTION;
                let above = Window::above(-window.beta);
                let score = -self.search(&child, depth, above, ply + 1, Node::NullWindow)?;
                if score >= window.beta {
                    return Ok(score);
                }
            }
        }

        let may_skip_late_quiets =
            node == Node::NullWindow && !in_check && depth == LATE_QUIET_PRUNING_DEPTH;
        let may_skip_losing_moves =
            !in_check && depth <= LOSING_MOVE_MAX_DEPTH && has_non_pawn_material;
        let futility_eval = corrected_eval.filter(|_| !is_pv && depth <= FUTILITY_MAX_DEPTH);
        let (table, corrections) = (self.table, self.corrections);
        let remember = |best_move: Option<Move>, score, bound| {
            if let Some(eval) = eval
                && best_move.is_none_or(|m| pos.is_quiet(m))
            {
                corrections.learn(pos, depth, eval, score, bound);
            }
            let entry = Entry {
                depth,
                bound,
                best_move,
                score: score_to_table(score, ply),
                eval,
            };
            table.store(key, entry);
        };

        let hash_move = entry
            .and_then(|entry| entry.best_move)
            .filter(|&m| pos.is_playable(m));
        let earlier = self.earlier_moves(ply);
        let mut picker = MovePicker::new(hash_move, self.killers[ply].clone(), earlier);
        let mut best_move = None;
        let mut tried = MoveList::new();
        let mut index = 0;
        loop {
            let may_skip = index > 0 && window.alpha > -TB_WIN_IN_MAX_PLY;
            let futility_limit = futility_eval
                .filter(|_| may_skip)
                .and_then(|eval| Some(eval + futility_margin(depth, index)?));
            let is_futile = |m, history| {
                futility_limit.is_some_and(|limit| limit + futility_bonus(history) <= window.alpha)
                    && pos.is_quiet(m)
                    && !pos.gives_check(m)
            };
            let Some(Picked { stage, m, history }) = picker.next(pos, self.history, is_futile)
            else {
                break;
            };
            let is_quiet = pos.is_quiet(m);
            let is_late_quiet =
                may_skip_late_quiets && is_quiet && index >= LATE_QUIET_PRUNING_INDEX;
            let is_losing =
                || may_skip_losing_moves && loses_material(pos, stage, m, is_quiet, depth);
            if is_late_quiet || is_futile(m, history) || may_skip && is_losing() {
                index += 1;
                continue;
            }

            let score = if index == 0 {
                let node = if is_pv {
                    Node::Principal
                } else {
                    Node::ParentWindow
                };
                self.search_move(pos, m, depth, window, ply, node)?
            } else {
                let reduction = late_move_reduction(pos, m, history, depth, index, is_pv);
                self.search_late_move(pos, m, depth, reduction, window, ply)?
            };
            if score >= window.beta {
                self.counts.cutoffs += 1;
                self.diagnostics.fail_highs.record(stage, index, depth);
                if is_quiet && !m.is_castling() {
                    self.add_killer(m, ply);
                }
                self.history
                    .learn_from_cutoff(pos, earlier, m, &tried, depth);
                remember(Some(m), score, Bound::Lower);
                return Ok(window.beta);
            }
            if score > window.alpha {
                window.alpha = score;
                best_move = Some(m);
            }
            tried.push(m);
            index += 1;
        }

        if index == 0 {
            return Ok(score_without_moves(pos, ply));
        }
        if best_move.is_none() {
            remember(None, window.alpha, Bound::Upper);
        } else if node != Node::NullWindow {
            remember(best_move, window.alpha, Bound::Exact);
        }
        Ok(window.alpha)
    }

    fn search_late_move(
        &mut self,
        pos: &Position,
        m: Move,
        depth: i32,
        reduction: i32,
        window: Window,
        ply: usize,
    ) -> Result<i32, Stopped> {
        let null = |worker: &mut Self, depth| {
            worker.search_move(
                pos,
                m,
                depth,
                Window::above(window.alpha),
                ply,
                Node::NullWindow,
            )
        };
        let mut score = null(self, depth - reduction)?;
        if reduction > 0 {
            self.diagnostics.reductions += 1;
            if score > window.alpha {
                self.diagnostics.reduction_retries += 1;
                score = null(self, depth)?;
            }
        }
        if score > window.alpha && !window.is_null() {
            score = self.search_move(pos, m, depth, window, ply, Node::ParentWindow)?;
        }
        Ok(score)
    }

    fn add_killer(&mut self, m: Move, ply: usize) {
        let killers = &mut self.killers[ply];
        if !killers.contains(&m) {
            if killers.is_full() {
                killers.pop();
            }
            killers.insert(0, m);
        }
    }

    fn quiescence(
        &mut self,
        pos: &Position,
        mut window: Window,
        ply: usize,
        plies: CheckPlies,
        eval: Option<i32>,
    ) -> Result<i32, Stopped> {
        self.counts.quiescence_nodes += 1;
        self.tick(ply)?;
        if pos.is_draw(ply) {
            return Ok(DRAW);
        }
        let mut moves = Ranked::default();
        if pos.in_check() {
            moves.fill_by_capture(pos, Wanted::Evasions);
            if moves.is_empty() {
                return Ok(-MATE + ply as i32);
            }
            if ply >= MAX_PLY || plies.evasions <= 0 {
                return Ok(self.evaluate(ply, pos));
            }
            let plies = CheckPlies {
                quiet_checks: plies.quiet_checks - 1,
                evasions: plies.evasions - 1,
            };
            return self.search_captures(pos, &mut moves, |_| true, window, ply, plies);
        }
        if !movegen::has_legal_move(pos) {
            return Ok(DRAW);
        }
        let eval = eval.unwrap_or_else(|| self.evaluate(ply, pos));
        if ply >= MAX_PLY {
            return Ok(eval);
        }
        let eval = self.corrections.correct(pos, eval);
        window.alpha = window.alpha.max(eval);
        if eval >= window.beta {
            return Ok(window.beta);
        }
        if eval + QUIESCENCE_DELTA_MARGIN <= window.alpha {
            return Ok(window.alpha);
        }
        let next_plies = CheckPlies {
            quiet_checks: plies.quiet_checks - 1,
            ..QUIESCENCE_CHECKS
        };
        let wins_a_pawn = |m| movepick::wins_a_pawn(pos, m);
        moves.fill_by_capture(pos, Wanted::CapturesAndQueening);
        window.alpha =
            self.search_captures(pos, &mut moves, wins_a_pawn, window, ply, next_plies)?;
        if window.alpha >= window.beta || plies.quiet_checks <= 0 {
            return Ok(window.alpha);
        }
        let is_safe = |m| pos.see_at_least(m, 0);
        moves.fill_by_capture(pos, Wanted::DirectChecks);
        self.search_captures(pos, &mut moves, is_safe, window, ply, next_plies)
    }

    fn search_captures(
        &mut self,
        pos: &Position,
        moves: &mut Ranked,
        is_worth_trying: impl Fn(Move) -> bool,
        mut window: Window,
        ply: usize,
        plies: CheckPlies,
    ) -> Result<i32, Stopped> {
        for m in moves.filter(|&m| is_worth_trying(m)) {
            let child = pos.play(m, &mut self.line);
            self.accumulators.enter(ply + 1, child.change());
            let window_below = window.for_opponent();
            let score = -self.quiescence(&child, window_below, ply + 1, plies, None)?;
            if score >= window.beta {
                self.counts.cutoffs += 1;
                return Ok(window.beta);
            }
            window.alpha = window.alpha.max(score);
        }
        Ok(window.alpha)
    }
}

fn loses_material(pos: &Position, stage: Stage, m: Move, is_quiet: bool, depth: i32) -> bool {
    let threshold = if is_quiet {
        -122 * depth
    } else {
        -52 * depth * depth
    };
    matches!(stage, Stage::Killers | Stage::Quiets | Stage::BadCaptures)
        && !pos.see_at_least(m, threshold)
        && !(pos.gives_check(m) && pos.see_at_least(m, -173 * depth))
}

fn score_to_table(score: i32, ply: usize) -> i32 {
    if score > MATE_IN_MAX_PLY {
        score + ply as i32
    } else if score < -MATE_IN_MAX_PLY {
        score - ply as i32
    } else {
        score
    }
}

fn score_from_table(score: i32, ply: usize) -> i32 {
    if score > MATE_IN_MAX_PLY {
        score - ply as i32
    } else if score < -MATE_IN_MAX_PLY {
        score + ply as i32
    } else {
        score
    }
}

fn cutoff_score(entry: &Entry, window: Window, ply: usize) -> Option<i32> {
    let score = score_from_table(entry.score, ply);
    let is_enough = match entry.bound {
        Bound::Exact => true,
        Bound::Lower => score >= window.beta,
        Bound::Upper => score <= window.alpha,
    };
    is_enough.then_some(score)
}

fn refine_eval(eval: i32, entry: &Entry, ply: usize) -> i32 {
    let score = score_from_table(entry.score, ply);
    match entry.bound {
        Bound::Exact => score,
        Bound::Lower => score.max(eval),
        Bound::Upper => score.min(eval),
    }
}

fn score_without_moves(pos: &Position, ply: usize) -> i32 {
    if pos.in_check() {
        -MATE + ply as i32
    } else {
        DRAW
    }
}

fn tablebase_score(pos: &Position, ply: usize, wdl: Wdl) -> i32 {
    if !movegen::has_legal_move(pos) {
        return score_without_moves(pos, ply);
    }
    match wdl {
        Wdl::Loss => -TB_WIN,
        Wdl::Draw => DRAW,
        Wdl::Win => TB_WIN,
    }
}

#[cfg(all(test, feature = "bundled"))]
mod tests;
