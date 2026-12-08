fn main() {
    slint_build::compile("ui/main.slint").expect("the interface (ui/*.slint) has errors");
}
