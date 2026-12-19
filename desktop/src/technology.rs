use crate::projects::string;
use rune::{Color, El, Icon};
use serde_json::Value;

fn brand(name: &str) -> Option<(&'static Icon, u32, u32)> {
    macro_rules! mark {
        ($slug:literal, $light:expr, $dark:expr) => {{
            static LOGO: Icon = Icon::svg(
                concat!("brand-", $slug),
                include_str!(concat!("../icons/technologies/", $slug, ".svg")),
            );
            (&LOGO, $light, $dark)
        }};
    }
    Some(match name.to_ascii_lowercase().as_str() {
        "laravel" => mark!("laravel", 0xef3020, 0xff6257),
        "next" | "next.js" | "nextjs" => mark!("nextdotjs", 0x101114, 0xffffff),
        "nuxt" | "nuxtjs" => mark!("nuxt", 0x009664, 0x00dc82),
        "sveltekit" | "svelte" => mark!("svelte", 0xff3e00, 0xff6638),
        "astro" => mark!("astro", 0x8927c5, 0xde91ff),
        "angular" => mark!("angular", 0xc41e5a, 0xff548d),
        "nestjs" | "nest" => mark!("nestjs", 0xe0234e, 0xff5378),
        "express" | "expressjs" => mark!("express", 0x101114, 0xffffff),
        "fastify" => mark!("fastify", 0x101114, 0xffffff),
        "vite" => mark!("vite", 0x8150ec, 0xbe99ff),
        "node" | "node.js" | "nodejs" => mark!("nodedotjs", 0x397b27, 0x98d576),
        "vue" | "vue-cli" | "vue.js" => mark!("vue", 0x42b883, 0x42b883),
        "react" | "react-scripts" => mark!("react", 0x007da8, 0x61dafb),
        "symfony" => mark!("symfony", 0x161616, 0xffffff),
        "django" => mark!("django", 0x0c4b33, 0x66dda8),
        "rust" => mark!("rust", 0x272727, 0xffffff),
        "go" | "golang" => mark!("go", 0x0088ad, 0x53d5f1),
        "rails" | "ruby on rails" => mark!("rubyonrails", 0xcb0014, 0xff5d60),
        "spring" | "spring boot" | "spring-boot" => mark!("spring", 0x4a8c22, 0x8acc5f),
        "dotnet" | ".net" => mark!("dotnet", 0x512bd4, 0xb499ff),
        "fastapi" => mark!("fastapi", 0x009688, 0x60dfc9),
        "flask" => mark!("flask", 0x171717, 0xf2f3f5),
        "python" => mark!("python", 0x3776ab, 0xffd343),
        "static" | "html" => mark!("html5", 0xe34f26, 0xff7554),
        "docker" | "compose" | "dockerfile" => mark!("docker", 0x1263cf, 0x66bfff),
        "supabase" => mark!("supabase", 0x179564, 0x3ecf8e),
        "postgres" | "postgresql" => mark!("postgresql", 0x35688f, 0x8dc8f4),
        "mysql" => mark!("mysql", 0x4479a1, 0x7bbdf2),
        "mariadb" => mark!("mariadb", 0x003545, 0xb5dae8),
        "mongo" | "mongodb" => mark!("mongodb", 0x2c8b3b, 0x64cd71),
        "redis" => mark!("redis", 0xd93028, 0xff625d),
        "rabbitmq" => mark!("rabbitmq", 0xd74d00, 0xff903e),
        "clickhouse" => mark!("clickhouse", 0xa87800, 0xffcc01),
        _ => return None,
    })
}

pub fn logo(name: &str, px: f32, dark: bool, opacity: f32) -> Option<El> {
    let (image, light, night) = brand(name)?;
    let color = Color::srgb(if dark { night } else { light });
    Some(
        rune::icon(image, px)
            .color(color.alpha(opacity))
            .key(image.name),
    )
}

pub fn project(site: &Value, px: f32, dark: bool, opacity: f32) -> Option<El> {
    logo(string(site, "framework"), px, dark, opacity)
        .or_else(|| logo(string(site, "runtime"), px, dark, opacity))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_frameworks_use_their_own_logo() {
        for name in [
            "laravel",
            "nextjs",
            "nuxt",
            "sveltekit",
            "astro",
            "angular",
            "nestjs",
            "express",
            "fastify",
            "vite",
            "node",
            "vue-cli",
            "react-scripts",
            "symfony",
            "django",
            "rust",
            "go",
            "rails",
            "spring",
            "dotnet",
            "fastapi",
            "flask",
            "static",
            "dockerfile",
            "compose",
            "supabase",
        ] {
            let (image, _, _) = brand(name).unwrap_or_else(|| panic!("Missing {name}"));
            assert!(image.body.contains("<path"));
        }
        assert_eq!(brand("Next.js").unwrap().0.name, "brand-nextdotjs");
        assert_eq!(brand("Laravel").unwrap().0.name, "brand-laravel");
        assert!(brand("unknown").is_none());
    }
}
