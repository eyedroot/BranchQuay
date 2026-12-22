use std::collections::{HashMap, HashSet};

struct Stage {
    base: String,
    name: Option<String>,
    body: Vec<String>,
}

fn keyword(text: &str) -> &str {
    text.split_whitespace().next().unwrap_or("")
}

fn parse(input: &str) -> (Vec<String>, Vec<Stage>) {
    let mut instructions = Vec::new();
    let mut current = String::new();
    for line in input.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !current.is_empty() {
            current.push('\n');
        }
        current.push_str(line.trim_end());
        if !trimmed.ends_with('\\') {
            instructions.push(current.trim_start().to_owned());
            current.clear();
        }
    }
    let mut globals = Vec::new();
    let mut stages: Vec<Stage> = Vec::new();
    for text in instructions {
        if keyword(&text).eq_ignore_ascii_case("FROM") {
            let words: Vec<_> = text
                .split_whitespace()
                .skip(1)
                .filter(|w| !w.starts_with("--"))
                .collect();
            if let Some(base) = words.first() {
                let name = words
                    .iter()
                    .position(|w| w.eq_ignore_ascii_case("as"))
                    .and_then(|i| words.get(i + 1))
                    .map(|s| s.to_lowercase());
                stages.push(Stage {
                    base: base.to_string(),
                    name,
                    body: Vec::new(),
                });
            }
        } else if let Some(stage) = stages.last_mut() {
            stage.body.push(text);
        } else if keyword(&text).eq_ignore_ascii_case("ARG") {
            globals.push(text);
        }
    }
    (globals, stages)
}

fn chain(stages: &[Stage]) -> anyhow::Result<Vec<usize>> {
    let mut indices = Vec::new();
    let mut seen = HashSet::new();
    let mut index = stages
        .len()
        .checked_sub(1)
        .ok_or_else(|| anyhow::anyhow!("Dockerfile has no FROM"))?;
    loop {
        anyhow::ensure!(seen.insert(index), "Dockerfile stage cycle");
        indices.push(index);
        let base = stages[index].base.to_lowercase();
        match stages
            .iter()
            .position(|s| s.name.as_deref() == Some(base.as_str()))
        {
            Some(parent) => index = parent,
            None => break,
        }
    }
    indices.reverse();
    Ok(indices)
}

fn sensitive_setting(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    matches!(keyword(&lower), "env" | "arg" | "label")
        && ["secret", "password", "token", "api_key", "private_key"]
            .iter()
            .any(|word| lower.contains(word))
}

fn resolve(root: &str, globals: &[String]) -> Option<String> {
    let mut vars = HashMap::new();
    for arg in globals.iter().filter(|line| !sensitive_setting(line)) {
        if let Some((key, value)) = arg.split_whitespace().nth(1)?.split_once('=') {
            vars.insert(key, value.trim_matches(['\'', '"']));
        }
    }
    let mut rest = root;
    let mut output = String::new();
    while let Some((prefix, tail)) = rest.split_once('$') {
        output.push_str(prefix);
        let (key, next) = if let Some(tail) = tail.strip_prefix('{') {
            tail.split_once('}')?
        } else {
            let len = tail
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                .count();
            tail.split_at(len)
        };
        output.push_str(vars.get(key)?);
        if output.len() > 512 {
            return None;
        }
        rest = next;
    }
    output.push_str(rest);
    let name = output.split(['@', ':']).next()?;
    (!output.contains('$') && matches!(name, "php" | "docker.io/library/php" | "library/php"))
        .then_some(output)
}

pub(crate) fn base_image(production: &str) -> Option<String> {
    let (globals, stages) = parse(production);
    let root = &stages[*chain(&stages).ok()?.first()?].base;
    resolve(root, &globals)
}

fn copy_paths(text: &str) -> anyhow::Result<Vec<String>> {
    let mut paths = text[keyword(text).len()..].trim();
    while paths.starts_with("--") {
        paths = paths
            .split_once(char::is_whitespace)
            .map_or("", |(_, tail)| tail.trim_start());
    }
    if paths.starts_with('[') {
        return Ok(serde_json::from_str(paths)?);
    }
    shlex::split(paths).ok_or_else(|| anyhow::anyhow!("Unsupported Dockerfile COPY paths"))
}

fn locale_only(text: &str) -> bool {
    let line = text.replace("\\\n", " ").to_ascii_lowercase();
    line.starts_with("run apk add ")
        && line.contains("glibc-")
        && line.contains(".apk")
        && line.contains("/glibc-compat/bin/localedef")
        && !line.contains(';')
        && line.split("&&").map(str::trim).all(|part| {
            part.starts_with("run apk add ")
                || part.starts_with("/usr/glibc-compat/bin/localedef ")
                || (part.starts_with("cat ")
                    && part.contains("| xargs ")
                    && part.contains("/glibc-compat/bin/localedef "))
                || (part.starts_with("rm ") && part.contains("glibc-"))
        })
}

pub(crate) fn derive(production: &str, arm64: bool) -> anyhow::Result<String> {
    let (globals, stages) = parse(production);
    let indices = chain(&stages)?;
    let base = &stages[indices[0]];
    anyhow::ensure!(
        resolve(&base.base, &globals).is_some(),
        "Final stage does not inherit a recognized PHP image"
    );
    let mut output: Vec<_> = globals
        .into_iter()
        .filter(|line| !sensitive_setting(line))
        .collect();
    output.push(format!("FROM {}", base.base));
    let mut copied_app = false;
    let skip_locales = arm64
        && indices
            .iter()
            .flat_map(|i| &stages[*i].body)
            .any(|line| locale_only(line));
    for index in indices {
        for text in &stages[index].body {
            let key = keyword(text).to_ascii_uppercase();
            let lower = text.to_ascii_lowercase();
            if matches!(
                key.as_str(),
                "CMD"
                    | "ENTRYPOINT"
                    | "VOLUME"
                    | "HEALTHCHECK"
                    | "EXPOSE"
                    | "USER"
                    | "ONBUILD"
                    | "LABEL"
            ) || sensitive_setting(text)
            {
                continue;
            }
            if skip_locales && (locale_only(text) || (key == "COPY" && lower.contains("glibc"))) {
                continue;
            }
            if lower.contains("--from=") {
                anyhow::ensure!(
                    !lower.contains("/usr/local/etc/php") && !lower.contains("/usr/local/lib/php"),
                    "PHP files from another build stage require the complete Dockerfile or Compose"
                );
                continue;
            }
            // Composer is normally copied from a build stage we omit. Keep mixed RUN steps intact.
            if key == "RUN" {
                let mut words = text.split_whitespace().skip(1);
                if matches!(
                    (words.next(), words.next(), words.next()),
                    (
                        Some("composer" | "/usr/local/bin/composer" | "/usr/bin/composer"),
                        Some("--version" | "-V"),
                        None
                    )
                ) {
                    continue;
                }
            }
            let mut php_config =
                key == "RUN" && lower.contains("/usr/local/etc/php") && !lower.contains("/var/www");
            if matches!(key.as_str(), "COPY" | "ADD") {
                let mut paths = copy_paths(text)?;
                php_config = paths
                    .pop()
                    .is_some_and(|s| s.starts_with("/usr/local/etc/php"));
                if paths
                    .iter()
                    .any(|v| matches!(v.as_str(), "." | "./" | "*" | "./*"))
                {
                    copied_app = true;
                    continue;
                }
            }
            if (copied_app && !php_config)
                || [
                    "composer.json",
                    "composer.lock",
                    "composer.phar",
                    "getcomposer.org/installer",
                    "composer install",
                    ".env",
                ]
                .iter()
                .any(|s| lower.contains(s))
            {
                continue;
            }
            output.push(text.clone());
        }
    }
    if skip_locales {
        output.push("# ARM64: skipped architecture-specific glibc locale setup".into());
    }
    Ok(output.join("\n") + "\n")
}

pub(crate) fn mix_script(path: &std::path::Path) -> Option<&'static str> {
    use std::fs;
    if !path.join("webpack.mix.js").is_file()
        || !path.join("resources").is_dir()
        || !path.join("public").is_dir()
    {
        return None;
    }
    let json: serde_json::Value =
        serde_json::from_slice(&fs::read(path.join("package.json")).ok()?).ok()?;
    if json["devDependencies"]["laravel-mix"].is_null()
        && json["dependencies"]["laravel-mix"].is_null()
    {
        return None;
    }
    let script = ["development", "dev"]
        .into_iter()
        .find(|key| json["scripts"][*key].is_string())?;
    if path.join("yarn.lock").is_file() && !path.join(".yarnrc.yml").exists() {
        Some(if script == "development" {
            "yarn run development"
        } else {
            "yarn run dev"
        })
    } else if path.join("package-lock.json").is_file() {
        Some(if script == "development" {
            "npm run development"
        } else {
            "npm run dev"
        })
    } else {
        None
    }
}

pub(crate) fn missing_assets(path: &std::path::Path) -> bool {
    let public = path.join("public");
    let manifest = public.join("mix-manifest.json");
    let Ok(bytes) = std::fs::read(manifest) else {
        return true;
    };
    let Ok(entries) = serde_json::from_slice::<std::collections::BTreeMap<String, String>>(&bytes)
    else {
        return true;
    };
    entries.values().any(|file| {
        let relative = file
            .split('?')
            .next()
            .unwrap_or_default()
            .trim_start_matches('/');
        !relative.is_empty()
            && !relative.contains("..")
            && !relative.contains("://")
            && !public.join(relative).is_file()
    })
}

pub(crate) fn mix_builder(script: &str) -> anyhow::Result<String> {
    let (lock,install)=match script {
        "yarn run development"|"yarn run dev"=>("yarn.lock","yarn install --frozen-lockfile --ignore-scripts --non-interactive --network-concurrency 4"),
        "npm run development"|"npm run dev"=>("package-lock.json","npm ci --ignore-scripts --no-audit --no-fund"),
        _=>anyhow::bail!("Unsupported Mix build command"),
    };
    Ok(format!(
        r#"FROM node:22-alpine AS bq_assets
WORKDIR /build
COPY package.json {lock} ./
RUN {install}
COPY artisan *.js ./
COPY resources/ ./resources/
COPY public/ ./public/
"#
    ))
}

// A backend can retain an unbuilt Mix entry point after its frontend moves elsewhere.
// Recognize only literal local paths. Never evaluate a project's PHP during discovery.
pub(crate) fn documentation_path(path: &std::path::Path) -> Option<String> {
    let text = std::fs::read_to_string(path.join("config/l5-swagger.php")).ok()?;
    let mut routes = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with(']') {
            routes = false;
        }
        let Some((raw, value)) = line.split_once("=>") else {
            continue;
        };
        let field = raw.trim().trim_matches(['\'', '"']);
        if field == "routes" && value.trim_start().starts_with('[') {
            routes = true;
            continue;
        }
        if !routes || field != "api" {
            continue;
        }
        let value = value.trim().trim_end_matches(',').trim();
        let route = value
            .strip_prefix('\'')
            .and_then(|v| v.strip_suffix('\''))
            .or_else(|| value.strip_prefix('"').and_then(|v| v.strip_suffix('"')))?;
        let route = route.strip_prefix('/').unwrap_or(route);
        if !route.is_empty()
            && route.len() <= 256
            && route.split('/').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            })
        {
            return Some(format!("/{route}"));
        }
        return None;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_standalone_composer_version_checks_with_the_unused_build_tool() {
        let input = "FROM php:8.2-fpm-alpine\nCOPY --from=composer:2 /usr/bin/composer /usr/local/bin/composer\nRUN composer --version\nRUN /usr/local/bin/composer -V\nRUN docker-php-ext-install pdo_pgsql\nCOPY . .\nRUN composer install\n";
        assert_eq!(
            derive(input, false).unwrap(),
            "FROM php:8.2-fpm-alpine\nRUN docker-php-ext-install pdo_pgsql\n"
        );
        let mixed = "FROM php:8.2\nRUN composer --version && docker-php-ext-install bcmath\n";
        assert_eq!(derive(mixed, false).unwrap(), mixed);
    }

    #[test]
    fn derives_inherited_php_and_excludes_application() {
        let input = "ARG VERSION=8.2\nFROM php:${VERSION}-fpm AS base\nRUN docker-php-ext-install pdo_mysql \\\n    bcmath\nFROM base\nCOPY . /app\nRUN composer install\nCMD [\"start\"]\n";
        let result = derive(input, false).unwrap();
        assert!(result.contains("docker-php-ext-install pdo_mysql"));
        assert!(!result.contains("COPY ."));
        assert!(!result.contains("composer install"));
        assert_eq!(base_image(input).as_deref(), Some("php:8.2-fpm"));
    }

    #[test]
    fn only_opens_static_relative_documentation_routes() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("config")).unwrap();
        for (route, expected) in [
            ("'/docs/ui'", Some("/docs/ui")),
            ("'//other-host'", None),
            ("'a/../b'", None),
            ("env('PATH')", None),
        ] {
            std::fs::write(
                dir.path().join("config/l5-swagger.php"),
                format!("'routes' => [\n'api' => {route},\n],"),
            )
            .unwrap();
            assert_eq!(documentation_path(dir.path()).as_deref(), expected);
        }
    }
    #[test]
    fn rejects_unrelated_base_and_cycles() {
        assert_eq!(base_image("FROM node:22"), None);
        assert!(derive("FROM b AS a\nFROM a AS b", false).is_err());
    }

    #[test]
    fn environment_omits_sensitive_directives_but_retains_tokenizer() {
        let docker = "FROM php:8.2-fpm\nARG DB_PASSWORD=dummy\nENV SERVICE_TOKEN=dummy\nRUN docker-php-ext-install tokenizer\nHEALTHCHECK CMD curl localhost\nCOPY . .";
        let text = derive(docker, false).unwrap();
        assert!(text.contains("install tokenizer"));
        assert!(!text.contains("dummy") && !text.contains("HEALTHCHECK"));
    }

    #[test]
    fn global_arg_expansion_is_unambiguous_and_ignores_irrelevant_values() {
        let docker = "ARG PHP=8\nARG PHP_TAG=8.2-cli\nARG BUILD_TOKEN=dummy\nFROM php:$PHP_TAG";
        assert_eq!(base_image(docker).as_deref(), Some("php:8.2-cli"));
        assert!(!derive(docker, false).unwrap().contains("dummy"));
    }
    #[test]
    fn json_form_copy_does_not_bake_application_or_env() {
        let text = derive(
            r#"FROM php:8.2
COPY [ ".", "/app" ]
RUN php artisan config:cache
COPY php.ini /usr/local/etc/php/php.ini
"#,
            false,
        )
        .unwrap();
        assert!(!text.contains("COPY [") && !text.contains("artisan"));
        assert!(text.contains("COPY php.ini"));
    }
    #[test]
    fn skips_only_locale_installer_on_arm() {
        let input = "FROM php:8-alpine\nCOPY ./glibc/* /tmp/\nRUN apk add glibc-2.apk glibc-i18n-2.apk && /usr/glibc-compat/bin/localedef -i en_US -f UTF-8 en_US.UTF-8\nRUN docker-php-ext-install bcmath\n";
        let arm = derive(input, true).unwrap();
        assert!(!arm.contains("apk add glibc"));
        assert!(arm.contains("docker-php-ext-install bcmath"));
        assert!(derive(input, false).unwrap().contains("apk add glibc"));
    }

    #[test]
    fn mix_is_separate_from_php_and_does_not_copy_the_checkout() {
        let text = mix_builder("yarn run development").unwrap();
        assert!(text.contains("FROM node:22-alpine AS bq_assets"));
        assert!(text.contains("--frozen-lockfile --ignore-scripts"));
        assert!(!text.contains("COPY . "));
        assert!(mix_builder("another command").is_err());
    }
    #[test]
    fn mixed_locale_build_steps_are_never_silently_discarded() {
        let text="FROM php:8-alpine\nRUN apk add glibc-2.apk && /usr/glibc-compat/bin/localedef -i en_US && docker-php-ext-install gd";
        assert!(derive(text, true)
            .unwrap()
            .contains("docker-php-ext-install gd"));
    }
    #[test]
    fn application_json_copy_is_excluded() {
        let text = "FROM php:8.2\nCOPY [\".\",\"/app\"]\nRUN php artisan cache:clear";
        assert_eq!(derive(text, false).unwrap(), "FROM php:8.2\n");
    }
}
