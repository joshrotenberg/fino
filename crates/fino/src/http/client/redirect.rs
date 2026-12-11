use fluent_uri::{Uri as ParsedUri, UriRef};
use hyper::{HeaderMap, Method, StatusCode, Uri, body::Bytes, header};

use super::{HttpError, default_port};

pub(super) fn target(
    current: &Uri,
    status: StatusCode,
    headers: &HeaderMap,
    remaining: u8,
) -> Result<Option<Uri>, HttpError> {
    if !matches!(
        status,
        StatusCode::MOVED_PERMANENTLY
            | StatusCode::FOUND
            | StatusCode::SEE_OTHER
            | StatusCode::TEMPORARY_REDIRECT
            | StatusCode::PERMANENT_REDIRECT
    ) {
        return Ok(None);
    }
    let mut locations = headers.get_all(header::LOCATION).iter();
    let Some(location) = locations.next() else {
        return Ok(None);
    };
    if remaining == 0 {
        return Err(error("redirect limit exceeded"));
    }
    if locations.next().is_some() {
        return Err(error("expected a single Location header"));
    }
    let location = location.to_str().map_err(error)?;
    let base_text = current.to_string();
    let base = ParsedUri::parse(base_text.as_str()).map_err(error)?;
    let resolved = UriRef::parse(location)
        .map_err(error)?
        .resolve_against(&base)
        .map_err(error)?;
    let base_authority = base.authority().expect("validated HTTP authority");
    let authority = resolved
        .authority()
        .ok_or_else(|| error("redirect URL needs a host"))?;
    let default = default_port(current.scheme_str() == Some("https"));
    let base_port = base_authority
        .port_to_u16()
        .map_err(error)?
        .unwrap_or(default);
    let port = authority.port_to_u16().map_err(error)?.unwrap_or(default);
    if authority.userinfo().is_some() {
        return Err(error("redirect URL must not contain credentials"));
    }
    if resolved.scheme() != base.scheme()
        || !authority.host().eq_ignore_ascii_case(base_authority.host())
        || port != base_port
    {
        return Err(error("redirect crosses the request origin"));
    }
    resolved
        .strip_fragment()
        .as_str()
        .parse()
        .map(Some)
        .map_err(error)
}

pub(super) fn rewrite_request(
    status: StatusCode,
    method: &mut Method,
    fields: &mut HeaderMap,
    body: &mut Bytes,
) {
    if status == StatusCode::SEE_OTHER
        || (matches!(status, StatusCode::MOVED_PERMANENTLY | StatusCode::FOUND)
            && *method == Method::POST)
    {
        if *method != Method::HEAD {
            *method = Method::GET;
        }
        *body = Bytes::new();
        for name in [
            header::CONTENT_DISPOSITION,
            header::CONTENT_ENCODING,
            header::CONTENT_LANGUAGE,
            header::CONTENT_LENGTH,
            header::CONTENT_LOCATION,
            header::CONTENT_RANGE,
            header::CONTENT_TYPE,
            header::EXPECT,
        ] {
            fields.remove(name);
        }
        for name in ["content-digest", "content-md5", "digest", "repr-digest"] {
            fields.remove(name);
        }
    }
}

fn error(message: impl std::fmt::Display) -> HttpError {
    HttpError::new("redirect", message)
}

#[cfg(test)]
mod tests {
    use hyper::header::HeaderValue;

    use super::*;

    #[test]
    fn locations_resolve_without_changing_origins() {
        let uri = "http://127.0.0.1:80/one/two?old".parse().unwrap();
        let mut headers = HeaderMap::new();
        for (location, expected) in [
            ("../new#part", "http://127.0.0.1:80/new"),
            ("?query=%20", "http://127.0.0.1:80/one/two?query=%20"),
            ("//127.0.0.1/absolute", "http://127.0.0.1/absolute"),
        ] {
            headers.insert(header::LOCATION, HeaderValue::from_static(location));
            let got = target(&uri, StatusCode::FOUND, &headers, 1)
                .unwrap()
                .unwrap();
            assert_eq!(got.to_string(), expected);
        }
        for location in [
            "//localhost/other",
            "http://127.0.0.1:8080/other",
            "https://127.0.0.1/other",
            "http://token@127.0.0.1/other",
            "/invalid%escape",
        ] {
            headers.insert(header::LOCATION, HeaderValue::from_static(location));
            let error = target(&uri, StatusCode::FOUND, &headers, 1).unwrap_err();
            assert_eq!(error.kind, "redirect", "{location}: {error}");
        }

        headers.insert(header::LOCATION, HeaderValue::from_static("/one"));
        assert_eq!(
            target(&uri, StatusCode::FOUND, &headers, 0)
                .unwrap_err()
                .to_string(),
            "@fino/http: redirect: redirect limit exceeded"
        );
        headers.append(header::LOCATION, HeaderValue::from_static("/two"));
        assert!(target(&uri, StatusCode::FOUND, &headers, 1).is_err());
        assert!(
            target(&uri, StatusCode::NOT_MODIFIED, &headers, 1)
                .unwrap()
                .is_none()
        );
        assert!(
            target(&uri, StatusCode::FOUND, &HeaderMap::new(), 1)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn https_redirects_match_the_effective_tls_port_and_disallow_downgrades() {
        let uri = "https://localhost/start".parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(
            header::LOCATION,
            HeaderValue::from_static("https://localhost:443/final"),
        );
        assert!(
            target(&uri, StatusCode::FOUND, &headers, 1)
                .unwrap()
                .is_some()
        );
        for destination in ["https://localhost:80/final", "http://localhost:443/final"] {
            headers.insert(header::LOCATION, HeaderValue::from_static(destination));
            assert_eq!(
                target(&uri, StatusCode::FOUND, &headers, 1)
                    .unwrap_err()
                    .kind,
                "redirect"
            );
        }
    }

    #[test]
    fn only_redirects_that_change_the_operation_discard_the_body() {
        for (code, original, expected, replay) in [
            (
                StatusCode::MOVED_PERMANENTLY,
                Method::POST,
                Method::GET,
                false,
            ),
            (StatusCode::FOUND, Method::POST, Method::GET, false),
            (StatusCode::FOUND, Method::PUT, Method::PUT, true),
            (StatusCode::SEE_OTHER, Method::PUT, Method::GET, false),
            (StatusCode::SEE_OTHER, Method::HEAD, Method::HEAD, false),
            (
                StatusCode::TEMPORARY_REDIRECT,
                Method::POST,
                Method::POST,
                true,
            ),
            (
                StatusCode::PERMANENT_REDIRECT,
                Method::POST,
                Method::POST,
                true,
            ),
        ] {
            let mut method = original;
            let mut fields = HeaderMap::new();
            fields.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain"));
            fields.insert(header::AUTHORIZATION, HeaderValue::from_static("loopback"));
            fields.insert("content-digest", HeaderValue::from_static("sha-256=:eAo=:"));
            fields.insert(header::EXPECT, HeaderValue::from_static("100-continue"));
            let mut body = Bytes::from_static(b"bytes");
            rewrite_request(code, &mut method, &mut fields, &mut body);
            assert_eq!(method, expected);
            assert_eq!(fields.contains_key(header::CONTENT_TYPE), replay);
            assert_eq!(fields.contains_key("content-digest"), replay);
            assert_eq!(fields.contains_key(header::EXPECT), replay);
            assert_eq!(body, if replay { b"bytes".as_slice() } else { b"" });
            assert_eq!(fields[header::AUTHORIZATION], "loopback");
        }
    }
}
