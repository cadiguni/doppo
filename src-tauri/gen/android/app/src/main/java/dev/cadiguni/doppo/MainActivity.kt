package dev.cadiguni.doppo

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.Settings
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import org.json.JSONObject

/**
 * Atividade principal do Doppo no Android.
 *
 * Além da interface (WebView do Tauri), expõe para o JavaScript um objeto
 * `window.DoppoAndroid` com o que só o Android sabe fazer:
 * - receber texto compartilhado de outros apps ("Compartilhar" → Doppo);
 * - pedir acesso a uma pasta no armazenamento do celular (ex.: Documents/Doppo).
 */
class MainActivity : TauriActivity() {
  @Volatile private var shared: String? = null
  private var webView: WebView? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    takeShare(intent)
  }

  // O app já estava aberto e recebeu outro "Compartilhar".
  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    if (takeShare(intent)) {
      webView?.post {
        webView?.evaluateJavascript("window.dispatchEvent(new Event('doppo-share'))", null)
      }
    }
  }

  // O "voltar" do Android é tratado pela interface (fecha diálogo, volta para a lista).
  override val handleBackNavigation: Boolean = false

  override fun onWebViewCreate(webView: WebView) {
    this.webView = webView
    webView.addJavascriptInterface(Bridge(), "DoppoAndroid")
    onBackPressedDispatcher.addCallback(
      this,
      object : OnBackPressedCallback(true) {
        override fun handleOnBackPressed() {
          webView.evaluateJavascript("window.doppoBack ? window.doppoBack() : false") { handled ->
            // Nada para fechar: vai para o fundo (sem matar o app, como o "voltar" da tela inicial).
            if (handled != "true") moveTaskToBack(true)
          }
        }
      },
    )
  }

  private fun takeShare(intent: Intent?): Boolean {
    if (intent?.action != Intent.ACTION_SEND) return false
    val text = intent.getStringExtra(Intent.EXTRA_TEXT) ?: return false
    val title = intent.getStringExtra(Intent.EXTRA_SUBJECT) ?: ""
    shared = JSONObject().put("title", title).put("text", text).toString()
    // Girar a tela recria a atividade com o mesmo intent: não repetir a nota.
    intent.action = Intent.ACTION_MAIN
    return true
  }

  private fun hasAllFilesAccess(): Boolean =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
      Environment.isExternalStorageManager()
    } else {
      ContextCompat.checkSelfPermission(this, Manifest.permission.WRITE_EXTERNAL_STORAGE) ==
        PackageManager.PERMISSION_GRANTED
    }

  inner class Bridge {
    /** JSON `{"title": "...", "text": "..."}` do último compartilhamento, ou null. Entrega uma vez só. */
    @JavascriptInterface
    fun takeSharedText(): String? {
      val s = shared
      shared = null
      return s
    }

    @JavascriptInterface
    fun hasAllFilesAccess(): Boolean = this@MainActivity.hasAllFilesAccess()

    /** Abre a tela do sistema para permitir "acesso a todos os arquivos". */
    @JavascriptInterface
    fun requestAllFilesAccess() {
      runOnUiThread {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
          try {
            startActivity(
              Intent(
                Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                Uri.parse("package:$packageName"),
              ),
            )
          } catch (e: Exception) {
            startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
          }
        } else {
          ActivityCompat.requestPermissions(
            this@MainActivity,
            arrayOf(
              Manifest.permission.READ_EXTERNAL_STORAGE,
              Manifest.permission.WRITE_EXTERNAL_STORAGE,
            ),
            1,
          )
        }
      }
    }

    /** Pasta "Documents" do armazenamento do celular. */
    @JavascriptInterface
    fun documentsDir(): String =
      Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOCUMENTS).absolutePath
  }
}
