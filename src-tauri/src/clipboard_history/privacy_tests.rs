use super::*;
use std::{hint::black_box, time::Instant};

const CODE_SNIPPETS: &[&str] = &[
    "const password = process.env.DB_PASSWORD;",
    "let token = config.token;",
    "pub token: Option<String>,",
    "password: string",
    "token: TokenType",
    "let token = Token::default();",
    "let token = Token::Eof;",
    "const token = ++runToken.current;",
    "const token = ++transitionToken;",
    "assert!(validate_base_url(\"https://user:password@example.com/v1\").is_err());",
    "password=process.env.PASSWORD",
    "const token = 'your_token';",
    "if (token == null) return;",
    "password = os.environ['PASSWORD']",
    "const apiKey = import.meta.env.VITE_API_KEY;",
    "let token = getToken();",
    "password = secrets.get('db')",
    "api_key = 'YOUR_API_KEY'",
    "api_key: <your-token>",
    "token = 'xxxxxxxxxxxxxxxx'",
    "secret = 'REDACTED'",
    "password: ********",
    "const id = 1735480012345;",
    "int otp_length = 6;",
    "let code = 123456;",
    "fn parse_token(token: &str) -> String",
    "Authorization: Bearer ${ACCESS_TOKEN}",
    "export const KEY = 'sk-example_abcdefghijklmnopqrstuvwxyz0123456789'",
    "const color = '#123456';",
    "id = 4111111111111112",
    "const ip = '127.0.0.1:8080';",
    "let password = self.password.clone();",
    "pub api_key: Option<String>",
    "let pwd = std::env::var(\"HOME\")?;",
    "password = getpass.getpass()",
    "const email = 'alice@example.com';",
    "const hash = 'ae2ff045303483aa7ff85176ef058cf51c380949';",
];

const COMMANDS: &[&str] = &[
    "git checkout 1587473",
    "mysql -u root -p -h 127.0.0.1",
    "mysql -h localhost -p$MYSQL_PASSWORD",
    "mysqldump --password=${DB_PASS} --all-databases",
    "docker run -p8080:8080 app",
    "curl -u \"user:${PASS}\" http://localhost:8080",
    "aws configure set aws_secret_access_key $AWS_SECRET_ACCESS_KEY",
    "echo 'password=$PASSWORD'",
    "curl -u user:$PASSWORD https://example.org",
    "curl --user 'alice:${API_KEY}' https://example.org",
    "git show ae2ff045303483aa7ff85176ef058cf51c380949",
    "curl -H 'Authorization: Bearer $TOKEN' https://api.example.com",
    "curl -H 'Authorization: Basic <base64>' http://localhost:8080/api",
    "export DB_PASSWORD=${PASSWORD:-}",
    "export API_KEY=\"$OPENAI_API_KEY\"",
    "pnpm install --frozen-lockfile",
    "ssh -i ~/.ssh/id_ed25519 ubuntu@10.0.0.1",
    "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQDemo user@host",
    "docker login --password-stdin",
    "mysql --password=$MYSQL_PWD mydb",
    "psql postgres://alice:$PGPASSWORD@localhost/db",
    "open https://localhost:8443/path?a=123456",
    "git clone git@github.com:example/project.git",
    "cargo test --locked --lib",
    "echo $PASSWORD | sudo -S true",
    "grep -e 'token=' .env",
    "pwd && ls -la",
    "echo 4012888888881882a",
    "curl --token %ACCESS_TOKEN%",
    "node --inspect=127.0.0.1:9229 app.js",
    "docker run -e TOKEN=$TOKEN app",
    "printf '%s' \"${API_KEY}\"",
    "env PASSWORD=$(security find-generic-password -w) ./run",
    "git log --pretty=%H",
];
const PLAIN: &[&str] = &[
    "123456",
    "654321",
    "42",
    "会议号 890123，周三下午见",
    "订单编号 12345678",
    "修改密码后重新登录",
    "验证码有六位数字",
    "工单 #7654321",
    "v1.2.3",
    "2026-12-26 11:10:10",
    "今天买票 12:30",
    "邮箱 abc@example.org",
    "13800138000",
    "4111 1111 1111 1112",
    "110105194912310021",
    "440000000000000000000",
    "/Users/test/Downloads/123456.txt",
    "验证码有效期 300 秒",
    "token budget 128000",
    "The login code expires after ten minutes.",
    "-----BEGIN PUBLIC KEY-----\nQUJDREVGR0hJSktMTU5PUFFSU1RVVldY",
    "release 12345678901234567890",
];
const SENSITIVE: &[&str] = &[
    "密码：Abc123!xyz",
    "curl -u user:pA55W0rd! https://host",
    "password=hunter",
    "OTP 074 915",
    "https://user:password@db.internal/v1",
    "your one-time password is 812639",
    "password=R3d@blue!",
    "export DB_PASSWORD='T1ny-test!'",
    r#"{"password":"Alpha-90!!"}"#,
    "curl -H 'Authorization: Bearer AbCdeFgHiJkLmNoP' https://host",
    "Authorization: Basic dGVzdDphYmNkZWY=",
    "mysql --password 'P9@ev!vx' db",
    "api_key=AbCdEf901234567",
    "clientSecret: 'fixture-7a9'",
    "access_token=AbCdEf0123456789",
    "postgres://alice:z0P%2Fpw@localhost/db",
    "https://user:pw@host/path",
    "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAABG5vbmU=",
    "-----BEGIN PRIVATE KEY-----\nQUJDREVGR0hJSktMTU5PUFFSU1RVVldY",
    "ghp_0123456789abcdefghijklmnopqrstuvwxyz",
    "sk-proj-AbCdEf1234567890AbCdEf1234567890AbCd",
    "AKIA1234567890ABCDEF",
    "xoxb-012345678901-012345678901-abcDEF",
    "sk_live_0123456789ABCDEFGHIJKL",
    "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ0ZXN0In0.ABCDEFGHIJKLMNOPQRST",
    "您的验证码是 548913，五分钟内有效",
    "动态码：9012",
    "校验码 654321",
    "OTP: 045612",
    "Your verification code is 456789",
    "123456 is your login code",
    "2FA: 87654321",
    "一次性密码为 742563",
    "验证码：1234",
    "您的验证码为853901，请勿转发",
    "4111111111111111",
    "卡号：4111 1111 1111 1111",
    "5555-5555-5555-4444",
    "3782 822463 10005",
    "11010519491231002X",
    "身份证号11010519491231002x",
    "echo safe\nexport API_KEY=secret12345\necho done",
    "git clone https://bot:Ab9!k9b@host/repo.git",
];

// Separate policy tradeoffs from supported formats. These can equally be order IDs,
// variable names, arbitrary text, or secrets. Include them in the wider denominator.
const AMBIGUOUS: &[&str] = &[
    "584019",
    "9371",
    "M3!mZk9#pA",
    "bV21czFFcWpscUQ2",
    "074 915",
];

// Additional challenge cases for measuring gaps outside the regression fixtures.
// Synthetic data only, including unlabelled / nonstandard secret formats.
const CHALLENGE: &[&str] = &[
    "Authorization: Bearer iQb2m48xwO1sTIy",
    "AWS_SECRET_ACCESS_KEY=aBcDeFgHij01xyZ0234mnapqrsTUVW5hJklmn6Ab",
    "mysql -u root -pT9ql4!Fx",
    "https://docs.internal/share?token=q7JtN-Zw9Gv",
    "token: 9d5ae623-1d92-4425-a059-55dc332155c9",
    "redis://:tH4Ui7pn@cache.local:6379",
    "export PRIVATE_KEY='-----BEGIN EC PRIVATE KEY-----\nQUJDREVGR0hJSktMTU5PUFFSU1RVVldY'",
    "临时口令：Wt7Qk!0s",
    "密码是：jK8rq4G7",
    "passphrase=R3d-Cat_94",
    "one time code: 7721",
    "G-862014 is your Google verification code.",
    "【应用】登录验证码为：938122，切勿泄露",
    "您本次登录的动态口令为 345819",
    "Code 908153. Do not share it.",
    "请在 60 秒内输入 791852 完成登录",
    "银行卡 4012 8888 8888 1881",
    "持卡人：测试  卡号：5555555555554444",
    "证件号码 11010519491231002X",
    "Card: 378282246310005",
];

#[test]
fn default_policy() {
    let filter = ClipboardPrivacy::default();
    for (kind, inputs, expected) in [
        ("source", CODE_SNIPPETS, false),
        ("command", COMMANDS, false),
        ("plain", PLAIN, false),
        ("sensitive", SENSITIVE, true),
        ("challenge", CHALLENGE, true),
    ] {
        for (i, text) in inputs.iter().enumerate() {
            assert_eq!(filter.blocks_text(text), expected, "{kind} fixture #{i}");
        }
    }
    for value in AMBIGUOUS {
        assert!(!filter.blocks_text(value));
    }
}

#[test]
fn independent_options_and_exact_source_matching() {
    let mut filter = ClipboardPrivacy {
        contacts: true,
        credentials: false,
        identifiers: false,
        codes: false,
        ..Default::default()
    };
    assert!(filter.blocks_text("test@example.org"));
    assert!(filter.blocks_text("+86 138 0013 8000"));
    assert!(!filter.blocks_text("密码：Abc123!xyz 验证码 123456 卡号 4111111111111111"));
    filter.excluded_apps.push(ExcludedApp {
        id: "app.vault".into(),
        name: "Vault".into(),
    });
    assert!(filter.excludes("app.vault"));
    assert!(!filter.excludes("app.vault.notes"));
    filter.paused = true;
    assert!(filter.blocks_text("ordinary"));
}

#[test]
#[ignore = "run in release mode with --ignored --nocapture"]
fn measure_clipboard_filter() {
    let filter = ClipboardPrivacy::default();
    let start = Instant::now();
    black_box(filter.blocks_text("first clipboard change"));
    println!("first use {:?}", start.elapsed());
    let long = "const value = fetchData(); // hello\n".repeat(3000);
    let long = &long[..100_000];
    for (name, inputs, positive, repeats) in [
        ("source", CODE_SNIPPETS, false, 300),
        ("command", COMMANDS, false, 300),
        ("plain", PLAIN, false, 300),
        ("sensitive", SENSITIVE, true, 300),
        ("ambiguous", AMBIGUOUS, true, 300),
        ("challenge", CHALLENGE, true, 300),
        ("100k", &[long][..], false, 200),
    ] {
        let errors = inputs
            .iter()
            .filter(|s| filter.blocks_text(s) != positive)
            .count();
        let mut costs = Vec::with_capacity(inputs.len() * repeats);
        for _ in 0..repeats {
            for s in inputs {
                let start = Instant::now();
                black_box(filter.blocks_text(black_box(s)));
                costs.push(start.elapsed());
            }
        }
        costs.sort_unstable();
        println!(
            "{name}: errors {errors}/{} p50 {:?} p95 {:?}",
            inputs.len(),
            costs[costs.len() / 2],
            costs[costs.len() * 95 / 100]
        );
    }
}
