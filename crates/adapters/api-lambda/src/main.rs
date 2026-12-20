//! `bootstrap`: the API on Lambda. API Gateway's JWT authorizer has already checked the Cognito
//! access token (issuer, audience, expiry, signature) before a request gets here, so who calls
//! is read from the claims it passes along; a request without them is anonymous and refused.
//!
//! Environment: `BUCKET` (the private bucket's name). Credentials come from the Lambda role.

use lambda_http::request::RequestContext;
use nanny_api_server::{Caller, Identify, parse_groups, router};
use nanny_object_s3::S3Objects;
use std::collections::HashMap;

/// Identity from the claims API Gateway's JWT authorizer verified.
#[derive(Clone, Copy, Debug, Default)]
struct JwtClaims;

/// `sub` and `cognito:groups` from verified claims.
fn caller_of(claims: &HashMap<String, String>) -> Option<Caller> {
    let subject = claims.get("sub").filter(|s| !s.is_empty())?.clone();
    let groups = claims
        .get("cognito:groups")
        .map(|g| parse_groups(g))
        .unwrap_or_default();
    Some(Caller { subject, groups })
}

impl Identify for JwtClaims {
    fn identify(&self, request: &lambda_http::http::request::Parts) -> Option<Caller> {
        match request.extensions.get::<RequestContext>()? {
            RequestContext::ApiGatewayV2(ctx) => {
                caller_of(&ctx.authorizer.as_ref()?.jwt.as_ref()?.claims)
            }
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), lambda_http::Error> {
    let bucket = std::env::var("BUCKET").map_err(|_| "BUCKET is not set")?;
    let config = aws_config::load_from_env().await;
    let store = S3Objects::new(aws_sdk_s3::Client::new(&config), bucket);
    lambda_http::run(router(store, JwtClaims)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claims(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn claims_become_a_caller() {
        let c = caller_of(&claims(&[("sub", "abc"), ("cognito:groups", "[writer]")])).unwrap();
        assert_eq!(c.subject, "abc");
        assert_eq!(c.groups, vec!["writer".to_string()]);
        let c = caller_of(&claims(&[("sub", "abc")])).unwrap();
        assert!(c.groups.is_empty());
        assert!(caller_of(&claims(&[("cognito:groups", "[writer]")])).is_none());
        assert!(caller_of(&claims(&[("sub", "")])).is_none());
    }

    #[test]
    fn a_request_without_an_authorizer_is_anonymous() {
        let (parts, _) = lambda_http::http::Request::new(()).into_parts();
        assert!(JwtClaims.identify(&parts).is_none());
    }

    #[test]
    fn verified_claims_in_the_request_context_identify_the_caller() {
        use lambda_http::aws_lambda_events::apigw::{
            ApiGatewayRequestAuthorizer, ApiGatewayRequestAuthorizerJwtDescription,
            ApiGatewayV2httpRequestContext,
        };
        let mut jwt = ApiGatewayRequestAuthorizerJwtDescription::default();
        jwt.claims = claims(&[("sub", "abc"), ("cognito:groups", "[reader]")]);
        let mut authorizer = ApiGatewayRequestAuthorizer::default();
        authorizer.jwt = Some(jwt);
        let mut ctx = ApiGatewayV2httpRequestContext::default();
        ctx.authorizer = Some(authorizer);
        let (mut parts, _) = lambda_http::http::Request::new(()).into_parts();
        parts.extensions.insert(RequestContext::ApiGatewayV2(ctx));
        let c = JwtClaims.identify(&parts).unwrap();
        assert_eq!(
            (c.subject.as_str(), c.groups),
            ("abc", vec!["reader".to_string()])
        );
    }
}
