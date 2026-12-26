//! What would swaps in landed blocks gain from a new route at their exact position?
//!
//! `reroute <market.json.gz> <blocks directory> <count>` starts from the recorded pools, follows
//! them through the next `count` blocks by their events, and searches a route for every swap it
//! can read. It prints one line per swap and a summary.

use anyhow::{Context, Result, bail};
use ethrex_quote::{
    AnyPool, Edge, FluidPool, Route, StablePool, V2Pool, V3Pool,
    fluid::{FluidState, Limits, Reserves},
    resting_prices, route,
    stable::StableState,
    v3::{V3State, v4_fees},
};
use ruint::aliases::U256;
use serde::Deserialize;
use serde_json::Value;
use std::{collections::HashMap, fs::File, str::FromStr, time::Instant};

const TRANSFER: &str = "0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef";
const APPROVAL: &str = "0x8c5be1e5ebec7d5bd14f71427d1e84f3dd0314c0f7b2291e5b200ac8c7c3b925";
const SYNC: &str = "0x1c411e9a96e071241c2f21f7726b17ae89e3cab4c78be50e062b03a9fffbbad1";
const V2_SWAP: &str = "0xd78ad95fa46c994b6551d0da85fc275fe613ce37657fb8d5e3d130840159d822";
const V3_SWAP: &str = "0xc42079f94a6350d7e6235f29174924f928cc2ac818eb64fed8004e115fbcca67";
const CAKE_SWAP: &str = "0x19b47279256b2a23a1665c810c8d55a1758940ee09377d4f8d26497a3577dc83";
const MINT: &str = "0x7a53080ba414158be7ec69b987b5fb7d07dee101fe85488f0853ae16239d0bde";
const BURN: &str = "0x0c396cd989a39f4459b5fa1aed6a9a8dcdbc45908acfd67e028cd568da98982c";
const V4_SWAP: &str = "0x40e9cecb9f5f1f1c5b9c97dec2917b7ee92e57ba5563708daca94dd84ad7112f";
const V4_MODIFY: &str = "0xf208f4912782fd25c7f114ca3723a2d5dd6f3bcc3ac8db5af63baa85f711d5ec";
const CURVE_SWAP: &str = "0x8b3e96f2b889fa771c53c981b40daf005f63f637f1869f707052d15a3dd97140";

/// Gas of the transaction that hands the new route to the router. No such transaction exists
/// yet, so the summary shows a range.
const DELIVERY: [u64; 4] = [0, 30_000, 60_000, 120_000];
/// How many blocks before its own block a route was searched, for the comparison with a good
/// router that does not sit in the builder.
const LAGS: usize = 3;

#[derive(Clone)]
enum Pool {
    V2(V2Pool),
    V3(Box<V3State>, V3Pool),
    Stable(StablePool),
    Fluid(Box<FluidPool>),
}

/// A pool with the numbers of its tokens. Curve pools have more than two, some not followed.
#[derive(Clone)]
struct Listed {
    pool: Pool,
    tokens: Vec<Option<usize>>,
    gas: u32,
    /// The fee changes from block to block, and no event tells it.
    moving_fee: bool,
    alive: bool,
}

type Market = Vec<Listed>;

/// A swap in one of the pools, as its event tells it.
struct Fill {
    pool: usize,
    from: usize,
    to: usize,
    amount_in: u128,
    amount_out: u128,
}

fn number<T: FromStr>(v: &Value) -> Result<T> {
    let text = v.as_str().map_or_else(|| v.to_string(), str::to_owned);
    text.parse()
        .ok()
        .with_context(|| format!("not a number: {v}"))
}

fn text<'a>(v: &'a Value, name: &str) -> &'a str {
    v[name].as_str().unwrap_or("")
}

fn hex(v: &Value) -> u128 {
    let digits = v.as_str().unwrap_or("0x0").trim_start_matches("0x");
    u128::from_str_radix(digits, 16).unwrap_or(0)
}

/// The `at`th 32-byte word, as the low 128 bits. Two's complement values that fit stay correct.
fn word(data: &str, at: usize) -> Option<u128> {
    let start = 2 + at * 64;
    u128::from_str_radix(data.get(start + 32..start + 64)?, 16).ok()
}

fn signed(data: &str, at: usize) -> Option<i128> {
    word(data, at).map(|v| v as i128)
}

fn topic(log: &Value, at: usize) -> &str {
    log["topics"][at].as_str().unwrap_or("")
}

fn list<T: FromStr>(v: &Value) -> Result<Vec<T>> {
    v.as_array().context("list")?.iter().map(number).collect()
}

fn pair<T: FromStr>(v: &Value) -> Result<[T; 2]> {
    Ok([number(&v[0])?, number(&v[1])?])
}

/// `None` for a pool that its own contract can no longer use.
fn load(p: &Value) -> Result<Option<Listed>> {
    let v4 = p.get("protocol_fee");
    let mut tokens = Vec::new();
    if p["stable"] != true {
        tokens = vec![Some(number(&p["token0"])?), Some(number(&p["token1"])?)];
    }
    let (pool, gas) = if let Some(r) = p.get("reserves") {
        let [a, b] = pair(r)?;
        (Pool::V2(V2Pool::new(a, b)), 60_000)
    } else if p["stable"] == true {
        for coin in p["coins"].as_array().context("coins")? {
            tokens.push(coin.as_u64().map(|c| c as usize));
        }
        let state = StableState {
            balances: list(&p["balances"])?,
            rates: list(&p["rates"])?,
            amp: number(&p["amp"])?,
            fee: number(&p["fee"])?,
            offpeg: number(&p["offpeg"])?,
            admin_fee: number(&p["admin_fee"])?,
            legacy: p["legacy"] == true,
        };
        let Some(pool) = StablePool::new(state) else {
            return Ok(None);
        };
        if f64::from(pool.size()) < 1e4 * 1e18 {
            return Ok(None);
        }
        (Pool::Stable(pool), 120_000)
    } else if p["fluid"] == true {
        let reserves = |v: &Value| -> Result<Option<Reserves>> {
            if !v.is_array() {
                return Ok(None);
            }
            Ok(Some(Reserves {
                real: pair(v)?,
                imaginary: [number(&v[2])?, number(&v[3])?],
            }))
        };
        let limits = |v: &Value| -> Result<Limits> {
            Ok(Limits {
                deposit: number(&v[0])?,
                withdraw: number(&v[1])?,
                borrow: number(&v[2])?,
                pay_back: number(&v[3])?,
                least: number(&v[4])?,
            })
        };
        let scale = |v: &Value| Ok::<_, anyhow::Error>((number(&v[0])?, number(&v[1])?));
        let state = FluidState {
            deposits: reserves(&p["deposits"])?,
            debts: reserves(&p["debts"])?,
            center_price: number(&p["center"])?,
            last_price: number(&p["last"])?,
            fee: number(&p["fee"])?,
            cut: number(&p["cut"])?,
            scale: [scale(&p["scale"][0])?, scale(&p["scale"][1])?],
            limits: [limits(&p["limits"][0])?, limits(&p["limits"][1])?],
        };
        let Some(pool) = FluidPool::new(state) else {
            return Ok(None);
        };
        (Pool::Fluid(Box::new(pool)), 190_000)
    } else {
        let fee = number(&p["fee"])?;
        let ticks = p["ticks"].as_array().context("ticks")?;
        let state = V3State {
            sqrt_price: number(&p["sqrt_price"])?,
            tick: number(&p["tick"])?,
            liquidity: number(&p["liquidity"])?,
            fees: match v4 {
                Some(protocol) => v4_fees(fee, number(protocol)?),
                None => [fee; 2],
            },
            spacing: number(&p["spacing"])?,
            tick_lo: number(&p["tick_lo"])?,
            tick_hi: number(&p["tick_hi"])?,
            ticks: ticks
                .iter()
                .map(|t| Ok((number(&t[0])?, number(&t[1])?)))
                .collect::<Result<_>>()?,
        };
        let Some(pool) = V3Pool::new(&state) else {
            return Ok(None);
        };
        let gas = match (v4, text(p, "venue")) {
            (Some(_), _) => 85_000,
            (None, "slip") => 220_000,
            _ => 75_000,
        };
        (Pool::V3(Box::new(state), pool), gas)
    };
    Ok(Some(Listed {
        pool,
        tokens,
        gas,
        moving_fee: text(p, "venue") == "slip",
        alive: true,
    }))
}

/// Where the pool swapped, before the event, and whether our maths gives the same output.
struct Seen {
    fill: Fill,
    exact: bool,
    /// Within a millionth: a swap for an exact output rounds the other way.
    close: bool,
}

fn near(ours: u128, theirs: u128) -> bool {
    ours.abs_diff(theirs) <= 1.max(theirs / 1_000_000)
}

/// The fee in millionths that makes the pool give just this output.
fn fee_paid(pool: &V3Pool, amount: u128, out: u128, zero_for_one: bool) -> Option<u32> {
    let gives = |fee| pool.with_fees([fee; 2])?.quote(amount, zero_for_one);
    let (mut low, mut high) = (0, 100_000);
    while low < high {
        let middle = (low + high) / 2;
        if gives(middle)? > out {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    near(gives(low)?, out).then_some(low)
}

impl Listed {
    fn quote(&self, amount: u128, from: usize, to: usize) -> Option<u128> {
        match &self.pool {
            Pool::V2(p) => p.quote(amount, from == 0),
            Pool::V3(_, p) => p.quote(amount, from == 0),
            Pool::Fluid(p) => p.quote(amount, from == 0),
            Pool::Stable(p) => p.quote(amount, from, to),
        }
    }

    /// Applies an event. `None` if it was not a swap between followed tokens.
    fn apply(&mut self, at: usize, log: &Value) -> Option<Seen> {
        let data = text(log, "data");
        let kind = topic(log, 0);
        let v4 = matches!(kind, V4_SWAP | V4_MODIFY);
        let swap = match (&mut self.pool, kind) {
            (_, TRANSFER | APPROVAL) => None,
            (Pool::V2(pool), SYNC) => {
                // The swap event comes after; keep the reserves before it there.
                *pool = V2Pool::new(word(data, 0)?, word(data, 1)?);
                None
            }
            (Pool::V3(state, pool), V3_SWAP | CAKE_SWAP | V4_SWAP) => {
                let (a, b) = (signed(data, 0)?, signed(data, 1)?);
                // V4 tells the trader's side.
                let (a, b) = if v4 { (-a, -b) } else { (a, b) };
                let (from, to, i, o) = if a > 0 { (0, 1, a, b) } else { (1, 0, b, a) };
                let (i, o) = (i.unsigned_abs(), o.unsigned_abs());
                let ours = pool.quote(i, from == 0).unwrap_or(0);
                if self.moving_fee && ours != o {
                    // The next swap likely pays what this one paid.
                    let fee = fee_paid(pool, i, o, from == 0);
                    if let Some(new) = fee.and_then(|fee| pool.with_fees([fee; 2])) {
                        state.fees = new.fees();
                        *pool = new;
                    }
                }
                state.sqrt_price = data
                    .get(2 + 2 * 64..2 + 3 * 64)
                    .and_then(|h| U256::from_str_radix(h, 16).ok())?;
                state.liquidity = word(data, 3)?;
                state.tick = signed(data, 4)? as i32;
                match pool.moved_to(state.sqrt_price, state.tick, state.liquidity) {
                    Some(moved) => *pool = moved.prepared(),
                    None => self.alive = false,
                }
                Some((from, to, i, o, ours))
            }
            (Pool::V3(state, pool), MINT | BURN | V4_MODIFY) => {
                let (lo, hi, change) = if v4 {
                    (signed(data, 0)?, signed(data, 1)?, signed(data, 2)?)
                } else {
                    let tick = |at| {
                        let t = topic(log, at);
                        u128::from_str_radix(t.get(34..66)?, 16)
                            .ok()
                            .map(|v| v as i128)
                    };
                    let mint = kind == MINT;
                    // A mint's data starts with who paid.
                    let much = signed(data, usize::from(mint))?;
                    (tick(2)?, tick(3)?, if mint { much } else { -much })
                };
                let (lo, hi) = (lo as i32, hi as i32);
                for (tick, change) in [(lo, change), (hi, -change)] {
                    // Ticks out of the recorded range do not matter.
                    if tick < state.tick_lo || tick > state.tick_hi || change == 0 {
                        continue;
                    }
                    match state.ticks.binary_search_by_key(&tick, |t| t.0) {
                        Ok(i) => state.ticks[i].1 += change,
                        Err(i) => state.ticks.insert(i, (tick, change)),
                    }
                }
                // A tick may now sum to zero and still be initialized: harmless to the maths.
                if lo <= state.tick && state.tick < hi {
                    state.liquidity = state.liquidity.checked_add_signed(change)?;
                }
                match V3Pool::new(state) {
                    Some(new) => *pool = new,
                    None => self.alive = false,
                }
                None
            }
            (Pool::Stable(pool), CURVE_SWAP) => {
                let (from, i) = (word(data, 0)? as usize, word(data, 1)?);
                let (to, o) = (word(data, 2)? as usize, word(data, 3)?);
                let next = pool.swap(i, from, to);
                let ours = next.as_ref().map_or(0, |(out, _)| *out);
                match next {
                    Some((_, next)) if ours == o => *pool = next,
                    _ => self.alive = false,
                }
                Some((from, to, i, o, ours))
            }
            // Anything else in these two changes state the events do not tell.
            (Pool::Stable(_) | Pool::Fluid(_), _) => {
                self.alive = false;
                None
            }
            _ => None,
        };
        let (from, to, amount_in, amount_out, ours) = swap?;
        Some(Seen {
            fill: Fill {
                pool: at,
                from: (*self.tokens.get(from)?)?,
                to: (*self.tokens.get(to)?)?,
                amount_in,
                amount_out,
            },
            exact: ours == amount_out,
            close: near(ours, amount_out),
        })
    }
}

/// The pools as the route search wants them, and which pool each edge came from.
fn edges(market: &Market) -> (Vec<usize>, Vec<Edge<'_>>) {
    let mut all = (Vec::new(), Vec::new());
    for (at, listed) in market.iter().enumerate().filter(|(_, l)| l.alive) {
        let tokens = &listed.tokens;
        for (i, a) in tokens.iter().enumerate() {
            for (j, b) in tokens.iter().enumerate().skip(i + 1) {
                let (Some(token0), Some(token1)) = (*a, *b) else {
                    continue;
                };
                let pool = match &listed.pool {
                    Pool::V2(p) => AnyPool::V2(p),
                    Pool::V3(_, p) => AnyPool::V3(p),
                    Pool::Fluid(p) => AnyPool::Fluid(p),
                    Pool::Stable(pool) => AnyPool::Stable {
                        pool,
                        token0: i,
                        token1: j,
                    },
                };
                all.0.push(at);
                all.1.push(Edge {
                    pool,
                    token0,
                    token1,
                    gas: listed.gas,
                });
            }
        }
    }
    all
}

/// One leg of a route found earlier, by pool rather than by edge.
#[derive(Clone)]
struct Step {
    pool: usize,
    from: usize,
    to: usize,
    /// Of what is in hand. `None` if it is borrowed.
    share: Option<f64>,
}

fn steps(
    found: &Route,
    from_pool: &[usize],
    edges: &[Edge],
    token: usize,
    amount: u128,
) -> Vec<Step> {
    let mut hand: HashMap<usize, u128> = HashMap::from([(token, amount)]);
    let mut all = Vec::new();
    for leg in &found.legs {
        let e = &edges[leg.pool];
        let (from, to) = if leg.zero_for_one {
            (e.token0, e.token1)
        } else {
            (e.token1, e.token0)
        };
        let have = hand.entry(from).or_default();
        let share = (!leg.borrowed && *have > 0).then(|| leg.amount_in as f64 / *have as f64);
        *have = have.saturating_sub(leg.amount_in);
        *hand.entry(to).or_default() += leg.amount_out;
        all.push(Step {
            pool: from_pool[leg.pool],
            from,
            to,
            share,
        });
    }
    all
}

/// What a route found earlier gives on this market. `None` if it cannot run or it borrows, which
/// needs the exact amounts of the day it was found.
fn follow(steps: &[Step], market: &Market, token: usize, out: usize, amount: u128) -> Option<u128> {
    let mut hand: HashMap<usize, u128> = HashMap::from([(token, amount)]);
    for step in steps {
        let have = hand.get(&step.from).copied().unwrap_or(0);
        let share = step.share?;
        let pay = if share >= 0.999_999 {
            have
        } else {
            (have as f64 * share) as u128
        };
        if pay == 0 {
            continue;
        }
        let listed = &market[step.pool];
        let place = |t| listed.tokens.iter().position(|x| *x == Some(t));
        let got = listed.quote(pay, place(step.from)?, place(step.to)?)?;
        *hand.entry(step.from).or_default() -= pay;
        *hand.entry(step.to).or_default() += got;
    }
    hand.get(&out).copied()
}

/// Net tokens and ETH that a transaction moved for its sender.
fn flows(
    call: &Value,
    who: &str,
    tokens: &HashMap<String, usize>,
    weth: usize,
    net: &mut HashMap<Option<usize>, i128>,
) {
    if call.get("error").is_some() {
        return;
    }
    let value = hex(&call["value"]) as i128;
    let kind = text(call, "type");
    if value > 0 && matches!(kind, "CALL" | "CREATE" | "CREATE2" | "SELFDESTRUCT") {
        if text(call, "from") == who {
            *net.entry(Some(weth)).or_default() -= value;
        }
        if text(call, "to") == who {
            *net.entry(Some(weth)).or_default() += value;
        }
    }
    for log in call["logs"].as_array().into_iter().flatten() {
        if topic(log, 0) != TRANSFER || log["topics"].as_array().is_none_or(|t| t.len() != 3) {
            continue;
        }
        let much = signed(text(log, "data"), 0).unwrap_or(0);
        let token = tokens.get(text(log, "address")).copied();
        let is = |at| topic(log, at).get(26..) == who.get(2..);
        if is(1) {
            *net.entry(token).or_default() -= much;
        }
        if is(2) {
            *net.entry(token).or_default() += much;
        }
    }
    for inner in call["calls"].as_array().into_iter().flatten() {
        flows(inner, who, tokens, weth, net);
    }
}

/// `(sold, bought, amount in, amount out)` if exactly one token went out and one came in.
/// `None` in place of a token that is not followed.
type Ends = (Option<usize>, Option<usize>, u128, u128);

fn ends(net: &HashMap<Option<usize>, i128>) -> Option<Ends> {
    let mut out = net.iter().filter(|(_, v)| **v < 0);
    let mut into = net.iter().filter(|(_, v)| **v > 0);
    let (Some(sold), None, Some(bought), None) = (out.next(), out.next(), into.next(), into.next())
    else {
        return None;
    };
    Some((
        *sold.0,
        *bought.0,
        sold.1.unsigned_abs(),
        bought.1.unsigned_abs(),
    ))
}

/// The same through our pools alone, if what they took and gave is one clean swap.
fn through_pools(fills: &[Fill]) -> Option<(usize, usize, u128, u128)> {
    let mut net: HashMap<usize, (i128, i128)> = HashMap::new();
    for f in fills {
        let sold = net.entry(f.from).or_default();
        sold.0 += f.amount_in as i128;
        sold.1 = sold.1.max(f.amount_in as i128);
        let bought = net.entry(f.to).or_default();
        bought.0 -= f.amount_out as i128;
        bought.1 = bought.1.max(f.amount_out as i128);
    }
    // Dust left between two pools is not a side of the trade.
    let sides: Vec<_> = net
        .iter()
        .filter(|(_, (n, most))| n.abs() > most / 10_000)
        .collect();
    let [(a, (x, _)), (b, (y, _))] = sides[..] else {
        return None;
    };
    match (*x > 0, *y > 0) {
        (true, false) => Some((*a, *b, x.unsigned_abs(), y.unsigned_abs())),
        (false, true) => Some((*b, *a, y.unsigned_abs(), x.unsigned_abs())),
        _ => None,
    }
}

#[derive(Default)]
struct Count {
    transactions: usize,
    readable: usize,
    followed: usize,
    clean: usize,
    pool_swaps: usize,
    exact: usize,
    close: usize,
    late: usize,
}

struct Row {
    /// Dollars that went in.
    size: f64,
    /// Whether every pool it used is one we follow.
    clean: bool,
    /// Whether our route also takes an arbitrage with borrowed tokens.
    arbitrage: bool,
    /// Dollars gained at its position, before and after the extra gas of the swaps.
    gross: f64,
    net: f64,
    gas_dollars: f64,
    /// Dollars gained by our route found 1, 2.. blocks earlier, without the builder.
    early: [Option<f64>; LAGS],
    micros: f64,
}

fn unpack(path: &str) -> Result<Value> {
    let file = File::open(path).with_context(|| path.to_owned())?;
    let mut json = serde_json::Deserializer::from_reader(flate2::read::GzDecoder::new(file));
    // Calls nest up to 1,024 deep, and each takes a few levels of JSON.
    json.disable_recursion_limit();
    Value::deserialize(&mut json).with_context(|| path.to_owned())
}

fn main() -> Result<()> {
    // Room to walk the deepest call traces.
    let work = std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(replay)?;
    work.join().expect("replay")
}

fn replay() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let [_, market_path, directory, count] = &args[..] else {
        bail!("usage: reroute <market.json.gz> <blocks directory> <count>");
    };
    let data: Value = unpack(market_path)?;
    let listed = data["tokens"].as_array().context("tokens")?;
    let names: Vec<&str> = listed.iter().map(|t| text(t, "name")).collect();
    let tokens: HashMap<String, usize> = listed
        .iter()
        .enumerate()
        .map(|(i, t)| (text(t, "address").to_owned(), i))
        .collect();
    let find = |name: &str| names.iter().position(|n| *n == name).context("token");
    let (weth, usdc) = (find("WETH")?, find("USDC")?);

    let mut market = Market::new();
    // A pool by its address, or by its id inside V4.
    let mut index: HashMap<String, usize> = HashMap::new();
    for p in data["pools"].as_array().context("pools")? {
        if let Some(pool) = load(p)? {
            let key = p["id"].as_str().unwrap_or(text(p, "address"));
            index.insert(key.to_lowercase(), market.len());
            market.push(pool);
        }
    }
    let first: u64 = number(&data["block"])?;
    let count: u64 = count.parse()?;
    eprintln!("{} pools at block {first}", market.len());

    let mut seen = Count::default();
    let mut rows = Vec::new();
    let mut starts: Vec<Market> = Vec::new();
    println!(
        "block,position,sold,bought,dollars,clean,gross_bps,net_dollars,old_legs,new_legs,arbitrage,search_us"
    );
    for number in first + 1..=first + count {
        let b = unpack(&format!("{directory}/{number}.json.gz"))?;
        starts.insert(0, market.clone());
        starts.truncate(LAGS);
        let base_fee = hex(&b["block"]["baseFeePerGas"]) as f64;
        let of = |name: &str| b[name].as_array().cloned().context("block part");
        let (receipts, traces) = (of("receipts")?, of("traces")?);
        for (position, (receipt, trace)) in receipts.iter().zip(&traces).enumerate() {
            if text(receipt, "transactionHash") != text(trace, "txHash") {
                bail!("block {number}: receipts and traces disagree at {position}");
            }
            seen.transactions += 1;
            let before = market.clone();
            let mut fills = Vec::new();
            for log in receipt["logs"].as_array().context("logs")? {
                let id = topic(log, 1).to_owned();
                let v4 = matches!(topic(log, 0), V4_SWAP | V4_MODIFY);
                let key = if v4 {
                    id
                } else {
                    text(log, "address").to_owned()
                };
                let Some(&at) = index.get(&key) else { continue };
                if topic(log, 0) == V2_SWAP {
                    let d = text(log, "data");
                    let w = |i| word(d, i).unwrap_or(0);
                    let sold = usize::from(w(0) == 0);
                    let (i, o) = (w(sold), w(2 + (1 - sold)));
                    seen.pool_swaps += 1;
                    // Right unless the pool swapped twice in this transaction.
                    let ours = before[at].quote(i, sold, 1 - sold);
                    seen.exact += usize::from(ours == Some(o));
                    seen.close += usize::from(near(ours.unwrap_or(0), o));
                    if let (Some(from), Some(to)) =
                        (before[at].tokens[sold], before[at].tokens[1 - sold])
                    {
                        fills.push(Fill {
                            pool: at,
                            from,
                            to,
                            amount_in: i,
                            amount_out: o,
                        });
                    }
                } else if let Some(s) = market[at].apply(at, log) {
                    seen.pool_swaps += 1;
                    seen.exact += usize::from(s.exact);
                    seen.close += usize::from(s.close);
                    fills.push(s.fill);
                }
            }
            let mut net = HashMap::new();
            let sender = text(receipt, "from");
            flows(&trace["result"], sender, &tokens, weth, &mut net);
            net.retain(|_, v| *v != 0);
            let Some((sold, bought, amount_in, amount_out)) = ends(&net) else {
                continue;
            };
            seen.readable += 1;
            let (Some(sold), Some(bought)) = (sold, bought) else {
                continue;
            };
            if sold == bought {
                continue; // Wrapping.
            }
            seen.followed += 1;
            // Front ends take fees that no route avoids. Where all of the swap went through
            // pools we follow, compare what the pools took and gave.
            let pools = through_pools(&fills).filter(|p| (p.0, p.1) == (sold, bought));
            let pools = pools.filter(|p| {
                p.2 as f64 > 0.9 * amount_in as f64 && p.3 as f64 > 0.9 * amount_out as f64
            });
            let clean = pools.is_some();
            seen.clean += usize::from(clean);
            let (_, _, amount, theirs) = pools.unwrap_or((sold, bought, amount_in, amount_out));

            let (_, all) = edges(&before);
            let prices = resting_prices(&all);
            let gas_price = base_fee * prices[weth] / prices[bought];
            let dollars = |t: usize, much: f64| much * prices[t] / prices[usdc] / 1e6;
            let time = Instant::now();
            let Some(ours) = route(&all, sold, bought, amount, gas_price, &prices) else {
                continue;
            };
            let micros = time.elapsed().as_secs_f64() * 1e6;
            let old_gas: u64 = fills.iter().map(|f| u64::from(before[f.pool].gas)).sum();
            // Unknown pools: their gas is unknown too, so count none saved or lost.
            let old_gas = if clean { old_gas } else { ours.gas };
            let gross = ours.amount_out as f64 - theirs as f64;
            let net = gross - gas_price * (ours.gas as f64 - old_gas as f64);
            let mut early = [None; LAGS];
            for (lag, start) in starts.iter().enumerate() {
                let (from_pool, all) = edges(start);
                let prices = resting_prices(&all);
                early[lag] = route(&all, sold, bought, amount, gas_price, &prices)
                    .map(|r| steps(&r, &from_pool, &all, sold, amount))
                    .and_then(|s| follow(&s, &before, sold, bought, amount))
                    .map(|out| dollars(bought, ours.amount_out as f64 - out as f64));
            }
            let arbitrage = ours.legs.iter().any(|leg| leg.borrowed);
            let size = dollars(sold, amount as f64);
            println!(
                "{number},{position},{},{},{size:.2},{clean},{:.3},{:.4},{},{},{arbitrage},{micros:.0}",
                names[sold],
                names[bought],
                gross / theirs as f64 * 1e4,
                dollars(bought, net),
                fills.len(),
                ours.legs.len(),
            );
            seen.late += usize::from(gross < 0.0);
            rows.push(Row {
                size,
                clean,
                arbitrage,
                gross: dollars(bought, gross),
                net: dollars(bought, net),
                gas_dollars: base_fee / 1e18 * dollars(weth, 1e18),
                early,
                micros,
            });
        }
    }
    summary(&seen, &rows, count);
    Ok(())
}

fn summary(seen: &Count, rows: &[Row], blocks: u64) {
    eprintln!(
        "{blocks} blocks, {} transactions, {} read as a swap of their sender, {} between followed tokens, {} of them wholly in followed pools",
        seen.transactions, seen.readable, seen.followed, seen.clean
    );
    eprintln!(
        "of {} pool swaps our maths gives {} exactly and {} within a millionth; our route gives less for {} swaps",
        seen.pool_swaps, seen.exact, seen.close, seen.late
    );
    for (clean, arbitrage, name) in [
        (true, false, "in followed pools"),
        (
            true,
            true,
            "in followed pools, new route also takes an arbitrage",
        ),
        (false, false, "elsewhere, fees included"),
        (
            false,
            true,
            "elsewhere, fees included, new route also takes an arbitrage",
        ),
    ] {
        let some = rows.iter();
        let some = some.filter(|r| r.clean == clean && r.arbitrage == arbitrage);
        let some: Vec<&Row> = some.collect();
        if some.is_empty() {
            continue;
        }
        let volume: f64 = some.iter().map(|r| r.size).sum();
        let gross: f64 = some.iter().map(|r| r.gross).sum();
        eprintln!(
            "{}: {} swaps, ${volume:.0}, gross gain ${gross:.2} = {:.2} bps",
            name,
            some.len(),
            gross / volume * 1e4
        );
        for delivery in DELIVERY {
            let after = |r: &&Row| r.net - delivery as f64 * r.gas_dollars;
            let winners: Vec<f64> = some.iter().map(after).filter(|n| *n > 0.0).collect();
            eprintln!(
                "  {delivery:>6} gas to deliver: {:>3} gain, ${:.2} in all",
                winners.len(),
                winners.iter().sum::<f64>()
            );
        }
        for lag in 0..LAGS {
            let both: Vec<f64> = some.iter().filter_map(|r| r.early[lag]).collect();
            eprintln!(
                "  over our own route found {} blocks before its block: ${:.2} on {} swaps",
                lag,
                both.iter().sum::<f64>(),
                both.len()
            );
        }
    }
    let mut times: Vec<f64> = rows.iter().map(|r| r.micros).collect();
    times.sort_by(f64::total_cmp);
    if let Some(middle) = times.get(times.len() / 2) {
        eprintln!("median search {middle:.0} us");
    }
}
