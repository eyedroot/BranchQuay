pub(crate) fn origin(domain: &str, port: u16, https: bool) -> String {
    let scheme = if https { "https" } else { "http" };
    format!("{scheme}://{}", authority(domain, port, https))
}

pub(crate) fn authority(domain: &str, port: u16, https: bool) -> String {
    if https && port == 443 {
        domain.to_owned()
    } else {
        format!("{domain}:{port}")
    }
}

#[cfg(test)]
mod tests {
    use super::authority;

    #[test]
    fn only_implicit_https_port_is_omitted() {
        assert_eq!(authority("app.localhost", 443, true), "app.localhost");
        assert_eq!(
            authority("app.localhost", 47832, true),
            "app.localhost:47832"
        );
        assert_eq!(authority("app.localhost", 443, false), "app.localhost:443");
    }
}
