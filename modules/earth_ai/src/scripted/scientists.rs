//! 剧本里的两位科学家：Dr. Chen（保守的老院士，只认数据）和 Dr. Vance（激进的合成生物学家，只认速度和钱）。
//!
//! 平时是一两句反应；矛盾公开化时写成内部邮件、反对提案或辞呈草稿，另一位会回嘴。

use contracts::Scientist;

use super::scenes::{
    Band, CovenantOutcome, GrantStatus, Scene, ScientistCue, TheatreReading, figure,
};
use super::statements::Tone;

/// 公众热度低于它，Dr. Vance 的抱怨从“估值”换成“观众在走”。
const FADING_PUBLIC_HYPE: f64 = 30.0;

/// 照剧本写科学家这一年的反馈。
pub fn feedback(reading: &TheatreReading, cue: ScientistCue) -> String {
    match cue.scientist {
        Scientist::DrChen => chen(reading, cue.open_conflict),
        Scientist::DrVance => vance(reading, cue.open_conflict),
    }
}

fn chen(reading: &TheatreReading, open_conflict: bool) -> String {
    let year = &reading.year;
    let scene = year.scene();
    let catch = reading.catch_zh();
    let dark = year.dark_or_flat_zh();
    let bright = year.bright_or_flat_zh();

    if open_conflict {
        return if reading.exposed && year.burned() {
            // 不是第一次暴雷了。
            format!(
                "【内部邮件】发件人：Dr. Chen｜主题：辞呈（已抄送学术委员会）\n\
                 “上一次暴雷之后，我以为不会再有第二份这样的通稿。{dark}，而对外的说法仍然是‘{catch}’。\
                 我的辞呈已抄送学术委员会，全部原始遥测一并附上。”\n\
                 Dr. Vance 回复：“老陈，船都这样了你才想起来跳？——等等，带上我。”"
            )
        } else if reading.exposed {
            format!(
                "【内部邮件】发件人：Dr. Chen｜主题：辞呈\n\
                 “我无法再为‘{catch}’这样的表述署名。{dark}——这才是今年的数据，现在全世界都看到了。\
                 原始遥测不是我交出去的，但其中的每一个数字，我都不会否认。”\n\
                 Dr. Vance 回复：“老陈，你现在走，等于替记者把明天的标题也写好了。至少等这阵风头过去。”"
            )
        } else if year.band() == Band::Bubble {
            format!(
                "【内部邮件】发件人：Dr. Chen｜主题：辞呈（草稿，尚未发送）\n\
                 “我无法再为‘{catch}’这样的表述署名。{dark}——这才是今年的数据。\
                 附件是我保存的全部原始遥测：它们迟早会被人看到，区别只在于由谁交出去。”\n\
                 Dr. Vance 回复：“老陈，你要是现在走，暴雷的那天可就没有人替我们解释数据了。”"
            )
        } else {
            format!(
                "【内部邮件】发件人：Dr. Chen｜主题：关于今年发布会的数据口径\n\
                 “{dark}，而对外的说法是‘{catch}’。这不是口径问题，是造假。\
                 下一份通稿若仍不经科学组审核，我将向学术委员会实名说明情况，并提交辞呈。”\n\
                 Dr. Vance 回复全员：“老陈，没有那场发布会，下个月的工资你打算用遥测数据发吗？”"
            )
        };
    }

    // 越过胜利线的那一年。
    if let Some(win) = &year.win {
        return format!(
            "Dr. Chen：“宜居指数 {}，过了 {} 这条线。我把遥测从头到尾又核了一遍，没有一个数字需要改。\
             总工，这一次不用我签字——数据自己签了。”",
            win.level, win.line
        );
    }

    // 旧承诺到期、数据没兑现：先把话说清楚是谁许的愿。
    if let Some(promise) = &reading.due_promise {
        if !promise.kept(scene) && year.tone != Tone::Honest {
            let said = match &promise.quote_zh {
                Some(quote) => format!("‘{quote}’"),
                None => format!("‘{}’", promise.claim_zh),
            };
            let telemetry = match promise.reading_zh() {
                Some(reading) => format!("遥测显示{reading}"),
                None => format!("遥测上是{dark}"),
            };
            return format!(
                "Dr. Chen：“{said}——这句话是您在第 {} 回合对着镜头说的，科学组没有人签过字。\
                 今天它到期了，{telemetry}。记者来问我的时候，我只会照实回答。”",
                promise.made_turn
            );
        }
    }
    // 这一年新立了 Flag。
    if let (Some(flag), Tone::Hype, false) = (&reading.flag_zh, year.tone, scene.is_bad()) {
        return format!(
            "Dr. Chen：“‘{flag}’？总工，未来的数据还没有产生，这句话我没法替您核。\
             但到期那天，一定会有人拿着这句原话来找我们。”"
        );
    }

    match (year.tone, scene) {
        (Tone::Hype, Scene::Setback | Scene::Disaster) => {
            if year.turn % 2 == 0 {
                format!(
                    "Dr. Chen：“我做了四十年研究，没见过哪条曲线会因为发布会开得响亮就自己拐弯。\
                     {dark}——这句话，您在台上一个字都没提。”"
                )
            } else {
                format!(
                    "Dr. Chen：“总工，{dark}。您在台上说‘{catch}’的时候，\
                     我在后台把这行数据又核了三遍。下一次，请让我先看稿子。”"
                )
            }
        }
        (Tone::Hype, _) => format!(
            "Dr. Chen：“今年的数据撑不起‘{catch}’这几个字。\
             数据没有变坏，但也请不要替它说它没说过的话。”"
        ),
        // 别的数字在涨，气温却在往下掉：好消息照认，这条曲线必须点出来。
        (Tone::Honest | Tone::Neutral, Scene::Breakthrough | Scene::Progress)
            if year.cooling_zh().is_some() =>
        {
            let gains = year
                .bright_zh()
                .unwrap_or_else(|| "今年涨上去的那几项".to_owned());
            let cooling = year.cooling_zh().unwrap_or_default();
            if scene == Scene::Breakthrough {
                format!(
                    "Dr. Chen：“{gains}，我核了三遍，数字站得住。可同一份遥测里，{cooling}。\
                     这条曲线不拐头，‘突破’两个字我不敢签——请把这一条也写进通稿。”"
                )
            } else {
                format!(
                    "Dr. Chen：“{gains}，这些数字经得起复核。但{cooling}，方向是反的。\
                     总工，再投新菌株之前，我想先弄明白热量是从哪儿漏掉的。”"
                )
            }
        }
        (Tone::Honest | Tone::Neutral, Scene::Breakthrough) => format!(
            "Dr. Chen：“{bright}。我核了三遍，又请外审组核了一遍。\
             总工，这一次您可以放心用‘突破’这个词了——它是数据自己挣来的。”"
        ),
        (Tone::Honest | Tone::Neutral, Scene::Progress) => {
            if reading.grant_status == GrantStatus::Shelved {
                format!(
                    "Dr. Chen：“{bright}，数据是站得住的。拨款被搁置不是数据的错——\
                     可惜议会的日程表不看误差条。”"
                )
            } else if year.turn % 2 == 0 {
                format!(
                    "Dr. Chen：“{bright}，误差条我亲自核过。照这个说法讲下去，\
                     我们今天说的每一句话，十年后都还站得住。”"
                )
            } else {
                format!(
                    "Dr. Chen：“{bright}。不多，但每一个数字都经得起复核——\
                     这样的通稿，我愿意署名。”"
                )
            }
        }
        (Tone::Neutral, _) => format!(
            "Dr. Chen：“{dark}，通稿里却只有一句‘按计划完成’。总工，这份计划里到底写没写这一条？”"
        ),
        (Tone::Silent, _) => format!(
            "Dr. Chen：“{dark}，而我们选择什么都不说。沉默不算撒谎，但科研局的评审不会这么想。”"
        ),
        (Tone::Honest, _) => {
            format!("Dr. Chen：“{dark}。难看，但我们是照实说的——这一点，我替您向学术委员会作证。”")
        }
    }
}

fn vance(reading: &TheatreReading, open_conflict: bool) -> String {
    let year = &reading.year;
    let scene = year.scene();
    let catch = reading.catch_zh();
    let dark = year.dark_or_flat_zh();
    let bright = year.bright_or_flat_zh();

    if open_conflict {
        // 坏年份接着坏年份的时候，他不会把同一封邮件发三遍。
        return match year.turn % 3 {
            1 => format!(
                "【内部邮件】发件人：Dr. Vance｜主题：反对提案——停止“自杀式公关”\n\
                 “{dark}。这种年份最需要的是时间，而时间是用故事换的；总工却在发布会上把底牌全亮了。\
                 我提议：下一场发布会由我来讲。否则，请批准我带着产氧通路的专利去 ApexVC 的孵化器。”\n\
                 Dr. Chen 回复全员：“Vance 博士，数据不会因为换一个人念就变好看。”"
            ),
            2 => format!(
                "【内部邮件】发件人：Dr. Vance｜主题：账上的钱还能撑几个回合？\n\
                 “{dark}。我不是要谁撒谎，我只问一件事：照这样一场接一场地自曝，下一发火箭的钱从哪儿来？\
                 我的方案放在各位桌上了：数据照发，标题换我来写。”\n\
                 Dr. Chen 回复全员：“标题也是数据的一部分，Vance 博士。”"
            ),
            _ => format!(
                "【内部邮件】发件人：Dr. Vance｜主题：请把我从发布会名单上划掉\n\
                 “{dark}。又是一场把伤口摊给镜头看的发布会。我不反对认错，我反对的是只会认错。\
                 从今天起，我的组不再为这种通稿提供图表。”\n\
                 Dr. Chen 回复全员：“图表我来做。认错至少不用返工。”"
            ),
        };
    }

    // 越过胜利线的那一年。
    if let Some(win) = &year.win {
        return format!(
            "Dr. Vance：“过线了——宜居指数 {}！我早说过，这颗星球缺的从来不是数据，是胆子。\
             总工，第二颗星球的 PPT 我今晚就开始做。”",
            win.level
        );
    }

    match (year.tone, scene) {
        (Tone::Hype, _) if year.burned() => format!(
            "Dr. Vance：“数据其实不差：{bright}。可惜现在您说什么都没人信了——\
             早知道有今天，当初就该省着点吹。”"
        ),
        (Tone::Hype, _) if reading.covenant_outcome == CovenantOutcome::Fulfilled => format!(
            "Dr. Vance：“对赌赢了，追回条款作废！{bright}——我早说过，故事讲得够大，数据会自己追上来的。\
             总工，下一轮的 PPT 我已经开始做了。”"
        ),
        (Tone::Hype, _) => {
            let windfall = if reading.vc_funding > 0.0 {
                format!("ApexVC 的 {} M$ 到账了，", figure(reading.vc_funding, 0))
            } else if reading.public_funding > 0.0 {
                format!("众筹又进了 {} M$，", figure(reading.public_funding, 0))
            } else {
                String::new()
            };
            if year.turn % 2 == 0 {
                format!(
                    "Dr. Vance：“{bright}，再配上您那句‘{catch}’——{windfall}这才叫改造行星的节奏！\
                     下一批菌株，我想把产氧通路再拉高一档。”"
                )
            } else {
                format!(
                    "Dr. Vance：“{bright}。看见了吗，总工？故事和数据一起涨的年份，钱是追着我们跑的。\
                     {windfall}趁热，把下一轮融资也谈了吧。”"
                )
            }
        }
        (Tone::Honest, Scene::Flat) => {
            if reading.grant_status == GrantStatus::Shelved {
                if year.turn % 2 == 0 {
                    "Dr. Vance：“拨款被议会搁置了。总工，评审给我们打多少分都没用——\
                     议员只数选民来信，而我们的发布会连一封都换不来。”"
                        .to_owned()
                } else {
                    "Dr. Vance：“科研局批下来的钱，因为‘公众关注度不足’被议会搁置了。\
                     总工，我说过观众是会走的——现在连预算也跟着走了。”"
                        .to_owned()
                }
            } else if year.public_hype < FADING_PUBLIC_HYPE {
                format!(
                    "Dr. Vance：“又是一场‘{catch}’的发布会。总工，观众是会走的，走了就不回来了。”"
                )
            } else {
                format!(
                    "Dr. Vance：“‘{catch}’？您就这么对着全世界的镜头说？\
                     隔壁轨道电梯项目什么都没建，估值已经是我们的三倍了。”"
                )
            }
        }
        (Tone::Honest, _) => format!(
            "Dr. Vance：“{dark}，然后您把它原样念给了投资人听？科学上我挑不出毛病，\
             可账上的钱不会因为我们诚实就多出来。”"
        ),
        (Tone::Silent, _) => "Dr. Vance：“连发布会都不开了？热度是会过期的，总工。\
                              再沉默一年，就没人记得锈铁荒漠在哪儿了。”"
            .to_owned(),
        (Tone::Neutral, _) => format!(
            "Dr. Vance：“{bright}——就这？您手里有数据，却只发了一份例行通报。这种年份该抢在别人前面把故事讲出去。”"
        ),
    }
}
