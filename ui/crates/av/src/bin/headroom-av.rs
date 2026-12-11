fn main() -> anyhow::Result<()> {
    headroom_av::run(std::env::args_os().skip(1))
}
