fn main() {
    #[cfg(windows)]
    {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("icons/icon.ico");
        r.set("ProductName", "Cutting Room");
        r.set("FileDescription", "Cutting Room");
        let _ = r.compile();
    }
}
