//! Android JNI : (rustls-platform-verifier App Context Android ). 
//!
//! Kotlin (`kotlin/NexusVLTls.kt`, ) `MobileCore` : 
//! ```kotlin
//! NexusVLTls.init(applicationContext)
//! ```
//! Mozilla (webpki-roots),. 
//! App rustls-platform-verifier Kotlin (Maven `rustls:rustls-platform-verifier`), work/mobile/M1.md. 

use jni::errors::LogErrorAndDefault;
use jni::objects::{JClass, JObject};
use jni::sys::jboolean;
use jni::EnvUnowned;

/// `app.nexusvl.core.NexusVLTls.init(context)`: true. , false( Java ), 
#[no_mangle]
pub extern "system" fn Java_app_nexusvl_core_NexusVLTls_init<'local>(mut env: EnvUnowned<'local>, _class: JClass<'local>, context: JObject<'local>) -> jboolean {
    let ok = env
        .with_env(|env| -> Result<bool, jni::errors::Error> {
            match rustls_platform_verifier::android::init_with_env(env, context) {
                Ok(()) => {
                    nexusvl_core::net::set_platform_tls_ready();
                    Ok(true)
                }
                Err(e) => {
 tracing::warn!(", : {e}");
                    Ok(false)
                }
            }
        })
        .resolve::<LogErrorAndDefault>();
    ok
}
