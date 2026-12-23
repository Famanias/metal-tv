package io.github.famanias.metaltv

import android.content.Context
import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResult
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts.StartIntentSenderForResult
import com.google.android.gms.auth.api.identity.AuthorizationRequest
import com.google.android.gms.auth.api.identity.AuthorizationResult
import com.google.android.gms.auth.api.identity.ClearTokenRequest
import com.google.android.gms.auth.api.identity.Identity
import com.google.android.gms.common.api.ApiException
import com.google.android.gms.common.api.CommonStatusCodes
import com.google.android.gms.common.api.Scope
import com.google.android.gms.tasks.Task
import com.google.android.gms.tasks.Tasks
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.tasks.await
import java.io.IOException
import java.io.InterruptedIOException
import java.util.UUID
import java.util.concurrent.ExecutionException
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException
import kotlin.coroutines.resume

private const val DRIVE_FILE = "https://www.googleapis.com/auth/drive.file"

private fun request() = AuthorizationRequest.builder().setRequestedScopes(listOf(Scope(DRIVE_FILE)))

/**
 * Lets the user choose an account, each time: Google would otherwise silently go on with the last
 * one, and the wrong one shows an empty library. Returns its token, or null if the user went back.
 */
suspend fun askGoogle(activity: ComponentActivity): String? {
    val client = Identity.getAuthorizationClient(activity)
    val result = try {
        val first = client.authorize(request().setPrompt(AuthorizationRequest.Prompt.SELECT_ACCOUNT).build()).await()
        val page = first.pendingIntent.takeIf { first.hasResolution() }
        if (page == null) first else {
            val answer = activity.show(IntentSenderRequest.Builder(page).build())
            client.getAuthorizationResultFromIntent(answer.data ?: return null)
        }
    } catch (e: ApiException) {
        if (e.statusCode == CommonStatusCodes.CANCELED) return null
        throw plain(e)
    }
    // On Google's page the box for Drive can be left empty.
    return result.accessToken?.takeIf { DRIVE_FILE in result.grantedScopes }
        ?: throw DriveError("Metal TV needs your permission to see its clips on Google Drive. Connect again and allow it.")
}

private suspend fun ComponentActivity.show(page: IntentSenderRequest): ActivityResult {
    lateinit var launcher: ActivityResultLauncher<IntentSenderRequest>
    try {
        return suspendCancellableCoroutine { go ->
            launcher = activityResultRegistry.register("google-${UUID.randomUUID()}", StartIntentSenderForResult()) { go.resume(it) }
            launcher.launch(page)
        }
    } finally {
        launcher.unregister()
    }
}

private fun plain(e: ApiException) =
    if (e.statusCode == CommonStatusCodes.NETWORK_ERROR) DriveError("There's no internet connection.")
    else DriveError("Google's sign-in didn't work (code ${e.statusCode}). Try again.")

/** Access tokens without asking the user, always for the account that was chosen. They last about an hour. */
class GoogleTokens(private val context: Context) : (String, String?) -> String {
    private var kept: Pair<String, String>? = null

    @Synchronized
    override fun invoke(email: String, refused: String?): String {
        kept?.let { (whose, token) -> if (whose == email && token != refused) return token }
        val client = Identity.getAuthorizationClient(context)
        if (refused != null) wait(client.clearToken(ClearTokenRequest.builder().setToken(refused).build()))
        val account = android.accounts.Account(email, "com.google")
        val result: AuthorizationResult = wait(client.authorize(request().setAccount(account).build()))
        val token = result.accessToken?.takeUnless { result.hasResolution() } ?: throw SignedOut()
        kept = email to token
        return token
    }

    private fun <T> wait(task: Task<T>): T = try {
        Tasks.await(task, 30, TimeUnit.SECONDS)
    } catch (_: InterruptedException) {
        Thread.currentThread().interrupt()
        throw InterruptedIOException()
    } catch (_: TimeoutException) {
        throw DriveError("Google didn't answer. Try again.")
    } catch (e: ExecutionException) {
        throw when (val why = e.cause) {
            is ApiException -> when (why.statusCode) {
                CommonStatusCodes.SIGN_IN_REQUIRED, CommonStatusCodes.INVALID_ACCOUNT, CommonStatusCodes.RESOLUTION_REQUIRED -> SignedOut()
                else -> plain(why)
            }
            else -> IOException("Google Play services", why)
        }
    }
}
