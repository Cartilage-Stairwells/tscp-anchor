pub mod deep_ali;
pub mod deep_ali_fri;
pub mod deep_ali_identity;
pub mod deep_ali_identity_wire;
pub mod deep_ali_wire;

pub mod edia;
pub mod owsl_bridge;

#[cfg(test)]
mod tests {
    use crate::edia::*;

    #[test]
    fn sanity_wire_test() {
        let mut agent = EdiaAgent::new(10);
        assert!(agent.ingest_telemetry().is_ok());
    }
}
pub mod poly_ir;
