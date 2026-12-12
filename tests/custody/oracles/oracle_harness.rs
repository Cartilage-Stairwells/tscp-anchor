// Independent oracle for the BabyBear radix-2 butterfly.
//
// The kernel is included only so its AVX-512 pass can be called. The oracle
// below shares no constants, helpers, or arithmetic with the kernel: it
// derives P, R mod P and R^-1 from first principles and computes the
// butterfly in plain modular arithmetic.
#[path = "/home/claude/tscp-pl-phase1/butterfly_avx512.rs"]
#[allow(dead_code, unused)]
mod kernel;

// ---- independent reference (no kernel code used) ----

fn is_prime_trial(n: u128) -> bool {
    if n < 2 { return false; }
    let mut d: u128 = 2;
    while d * d <= n {
        if n % d == 0 { return false; }
        d += 1;
    }
    true
}

fn mulmod(a: u128, b: u128, m: u128) -> u128 { (a % m) * (b % m) % m }

fn powmod(mut base: u128, mut exp: u128, m: u128) -> u128 {
    let mut acc: u128 = 1 % m;
    base %= m;
    while exp > 0 {
        if exp & 1 == 1 { acc = mulmod(acc, base, m); }
        base = mulmod(base, base, m);
        exp >>= 1;
    }
    acc
}

struct Ref {
    p: u128,
    r_mod_p: u128,  // 2^64 mod p
    r_inv: u128,    // (2^64)^-1 mod p, via Fermat (p prime)
}

impl Ref {
    fn new() -> Self {
        // BabyBear prime written out independently: 2^31 - 2^27 + 1.
        let p: u128 = (1u128 << 31) - (1u128 << 27) + 1;
        assert!(is_prime_trial(p), "P must be prime for Fermat inverse");
        let r_mod_p = (1u128 << 64) % p;
        let r_inv = powmod(r_mod_p, p - 2, p);
        assert_eq!(mulmod(r_mod_p, r_inv, p), 1, "R * R^-1 must be 1 mod p");
        Ref { p, r_mod_p, r_inv }
    }
    // Montgomery-domain value m represents plain value m * R^-1 mod p.
    fn decode(&self, m: u64) -> u128 { mulmod(m as u128, self.r_inv, self.p) }
    fn encode(&self, x: u128) -> u64 { mulmod(x, self.r_mod_p, self.p) as u64 }
    // Expected Montgomery-domain outputs of one butterfly pass on element (a, b, w).
    fn butterfly(&self, a_m: u64, b_m: u64, w_m: u64) -> (u64, u64) {
        let a = self.decode(a_m);
        let b = self.decode(b_m);
        let w = self.decode(w_m);
        let t = mulmod(b, w, self.p);
        let a_new = (a + t) % self.p;
        let b_new = (a + self.p - t) % self.p;
        (self.encode(a_new), self.encode(b_new))
    }
}

// ---- deterministic inputs ----

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0
    }
}

fn run_case(r: &Ref, n: usize, seed: u64, edge: bool) -> Result<(), String> {
    let half = n / 2;
    let mut rng = Lcg(seed);
    let pick = |rng: &mut Lcg| -> u64 {
        if edge {
            match rng.next() % 4 { 0 => 0, 1 => 1, 2 => (r.p - 1) as u64, _ => rng.next() % (r.p as u64) }
        } else {
            rng.next() % (r.p as u64)
        }
    };
    // Montgomery-domain inputs, all canonical (< p).
    let data_m: Vec<u64> = (0..n).map(|_| pick(&mut rng)).collect();
    let tw_m: Vec<u64> = (0..half).map(|_| pick(&mut rng)).collect();

    // Oracle output.
    let mut expect = vec![0u64; n];
    for i in 0..half {
        let (a_new, b_new) = r.butterfly(data_m[i], data_m[half + i], tw_m[i]);
        expect[i] = a_new;
        expect[half + i] = b_new;
    }

    // Kernel output (AVX-512 pass). Caller must have checked CPU support.
    let mut got = data_m.clone();
    unsafe { kernel::avx512_butterfly_pass_runtime(got.as_mut_ptr(), tw_m.as_ptr(), n) };

    for i in 0..n {
        if got[i] != expect[i] {
            return Err(format!("n={} seed={} edge={} idx={} kernel={} oracle={}",
                n, seed, edge, i, got[i], expect[i]));
        }
    }
    Ok(())
}

fn main() {
    let r = Ref::new();
    println!("independent constants: P={} R mod P={}", r.p, r.r_mod_p);

    if !is_x86_feature_detected!("avx512f") {
        println!("no AVX-512 on this host; nothing to compare");
        std::process::exit(2);
    }

    // Sizes: multiples of 16 (SIMD path), plus n=48 (half=24, exercises scalar tail).
    let sizes = [16usize, 32, 48, 64, 256, 1024, 4096, 65536];
    let mut cases = 0usize;
    let mut failures = Vec::new();
    for &n in &sizes {
        for seed in 1..=8u64 {
            for &edge in &[false, true] {
                cases += 1;
                if let Err(e) = run_case(&r, n, seed * 7919 + n as u64, edge) {
                    failures.push(e);
                }
            }
        }
    }
    println!("independent oracle: {} cases, {} mismatches", cases, failures.len());
    for f in failures.iter().take(10) { println!("  MISMATCH {}", f); }
    if !failures.is_empty() { std::process::exit(1); }
    println!("PASS: kernel AVX-512 pass equals independent oracle on all cases");
}
